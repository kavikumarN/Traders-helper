use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Weekday};
use serde::Serialize;

use crate::{CashFlow, Moneyness, Paise, Settings, Trade};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Normal,
    ReducedRisk,
    PaperOnly,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Account {
    pub equity: Paise,
    pub peak: Paise,
    pub drawdown_pct: f64,
    pub stage: Stage,
    /// The most a single live trade may lose. Also the size of 1R.
    pub risk_limit: Paise,
}

/// Account state from everything booked strictly before `before`.
///
/// Drawdown is measured from the highest equity reached. Deposits and withdrawals move
/// the equity and the peak together, so adding money never hides a drawdown.
pub fn account_at(
    settings: &Settings,
    trades: &[Trade],
    flows: &[CashFlow],
    before: NaiveDateTime,
) -> Account {
    // The bool puts a deposit ahead of a trade booked at the same moment.
    let mut events: Vec<(NaiveDateTime, bool, Paise)> = flows
        .iter()
        .map(|f| (f.date.and_time(NaiveTime::MIN), false, f.amount))
        .chain(trades.iter().filter(|t| t.is_live()).filter_map(|t| {
            let exit = t.input.exit_at?;
            // The start capital already reflects anything booked before the trial.
            (exit.date() >= settings.trial_start).then_some((exit, true, t.net(settings)?))
        }))
        .filter(|(at, ..)| *at < before)
        .collect();
    events.sort_by_key(|(at, is_trade, _)| (*at, *is_trade));

    let mut equity = settings.start_capital;
    let mut peak = equity;
    for (_, is_trade, amount) in events {
        equity += amount;
        if !is_trade {
            peak += amount;
        }
        peak = peak.max(equity);
    }

    let drawdown_pct = if peak > 0 {
        (peak - equity) as f64 * 100.0 / peak as f64
    } else {
        100.0
    };
    let stage = if drawdown_pct >= settings.drawdown_paper_pct {
        Stage::PaperOnly
    } else if drawdown_pct >= settings.drawdown_reduce_pct {
        Stage::ReducedRisk
    } else {
        Stage::Normal
    };
    let risk_limit = match stage {
        Stage::Normal => settings.max_risk,
        // Kept above zero so that R stays defined for a trade taken against the rules.
        _ => ((equity as f64 * settings.reduced_risk_pct / 100.0) as Paise)
            .min(settings.max_risk)
            .max(1_00),
    };
    Account { equity, peak, drawdown_pct, stage, risk_limit }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Block {
    PaperOnly,
    WeekLoss,
    DayLoss,
    DayProfit,
    MaxBuys,
    OpenTrade,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DayStatus {
    pub buys: i64,
    pub day_net: Paise,
    pub week_r: f64,
    /// Every reason a new live trade isn't allowed. Empty means it is allowed.
    pub blocks: Vec<Block>,
}

fn week_start(date: NaiveDate) -> NaiveDate {
    date - Duration::days(date.weekday().num_days_from_monday().into())
}

/// Limits as they stood at `at`, counting only what had already happened.
/// `skip` leaves one trade out, so that a trade can be judged against the state it was entered in.
pub fn day_status(
    settings: &Settings,
    trades: &[Trade],
    flows: &[CashFlow],
    at: NaiveDateTime,
    skip: Option<&Trade>,
) -> DayStatus {
    let today = at.date();
    let earlier: Vec<&Trade> = trades
        .iter()
        .filter(|t| t.is_live())
        .filter(|t| match skip {
            // Two trades entered in the same minute keep a stable order by id.
            Some(s) => (t.input.entry_at, &t.id) < (s.input.entry_at, &s.id),
            None => t.input.entry_at <= at,
        })
        .collect();
    let booked = |t: &&&Trade| t.input.exit_at.is_some_and(|x| x <= at);

    let buys = earlier.iter().filter(|t| t.input.entry_at.date() == today).count() as i64;
    let day_net = earlier
        .iter()
        .filter(booked)
        .filter(|t| t.input.exit_at.is_some_and(|x| x.date() == today))
        .filter_map(|t| t.net(settings))
        .sum();
    let monday = week_start(today);
    let week_r: f64 = earlier
        .iter()
        .filter(booked)
        .filter(|t| t.input.exit_at.is_some_and(|x| x.date() >= monday))
        .filter_map(|t| t.result_r(settings))
        .sum();
    let open = earlier.iter().any(|t| t.input.exit_at.is_none_or(|x| x > at));

    let mut blocks = Vec::new();
    // One minute later, so a trade booked exactly at `at` counts.
    let account = account_at(settings, trades, flows, at + Duration::minutes(1));
    if account.stage == Stage::PaperOnly {
        blocks.push(Block::PaperOnly);
    }
    if week_r <= -settings.week_loss_limit_r + 1e-9 {
        blocks.push(Block::WeekLoss);
    }
    if day_net <= -settings.day_loss_limit {
        blocks.push(Block::DayLoss);
    }
    if day_net >= settings.day_profit_limit {
        blocks.push(Block::DayProfit);
    }
    if buys >= settings.max_buys_per_day {
        blocks.push(Block::MaxBuys);
    }
    if open {
        blocks.push(Block::OpenTrade);
    }
    DayStatus { buys, day_net, week_r, blocks }
}

/// Entry rule 1: 9:45-12:00 or 13:30-14:45, Monday to Friday. Market holidays are not known here.
pub fn in_entry_window(at: NaiveDateTime) -> bool {
    let minute = at.time().signed_duration_since(NaiveTime::MIN).num_minutes();
    let weekend = matches!(at.weekday(), Weekday::Sat | Weekday::Sun);
    !weekend && ((9 * 60 + 45..=12 * 60).contains(&minute) || (13 * 60 + 30..=14 * 60 + 45).contains(&minute))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StopSize {
    pub quantity: i64,
    /// The widest premium stop that stays inside the risk limit.
    pub premium_stop: Paise,
    /// The same stop in index points, capped at the index stop rule.
    pub index_stop: Paise,
    pub capped_by_rule: bool,
}

pub fn largest_stop(settings: &Settings, risk_limit: Paise, lots: i64, moneyness: Moneyness) -> Option<StopSize> {
    let delta = match moneyness {
        Moneyness::Atm => settings.delta_atm,
        Moneyness::Itm1 => settings.delta_itm1,
        Moneyness::Other => return None,
    };
    let quantity = lots * settings.lot_size;
    let charges = if settings.risk_includes_charges { settings.charges_allowance } else { 0 };
    let premium_stop = (risk_limit - charges).max(0) / quantity;
    let index_stop = (premium_stop as f64 / delta) as Paise;
    Some(StopSize {
        quantity,
        premium_stop,
        index_stop: index_stop.min(settings.max_index_stop),
        capped_by_rule: index_stop > settings.max_index_stop,
    })
}
