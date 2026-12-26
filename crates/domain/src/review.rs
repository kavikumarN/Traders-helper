use chrono::{Datelike, NaiveDate, NaiveDateTime, NaiveTime, Weekday};
use serde::Serialize;

use crate::{Block, CashFlow, Mode, Moneyness, Paise, Settings, Setup, Side, Trade, TradeInput, day_status, in_entry_window};

/// A live rule that a logged trade broke. Trades are always accepted into the log: a log that
/// refuses rule-breaking trades would hide exactly what it exists to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Break {
    NoStop,
    TooManyLots,
    RiskTooHigh,
    IndexStopTooWide,
    TargetTooClose,
    EntryRulesNotMet,
    OutsideWindow,
    WrongExpiry,
    WrongStrike,
    PaperOnlySetup,
    ExitedLate,
    DuringPaperOnly,
    AfterWeekLoss,
    AfterDayLoss,
    AfterDayProfit,
    TooManyBuys,
    AddedToOpenTrade,
}

/// Planned loss if the stop is hit, including charges when the risk limit has to cover them.
pub fn planned_risk(settings: &Settings, t: &TradeInput) -> Option<Paise> {
    let (entry, stop, quantity) = (t.entry_premium, t.stop_premium?, t.quantity());
    let charges = if settings.risk_includes_charges { settings.charges(quantity, entry, stop) } else { 0 };
    Some((entry - stop) * quantity + charges)
}

fn index_stop_points(t: &TradeInput) -> Option<Paise> {
    let (entry, stop) = (t.index_entry?, t.index_stop?);
    Some(match t.side {
        Side::Ce => entry - stop,
        Side::Pe => stop - entry,
    })
}

fn index_target_points(t: &TradeInput) -> Option<Paise> {
    let (entry, target) = (t.index_entry?, t.index_target?);
    Some(match t.side {
        Side::Ce => target - entry,
        Side::Pe => entry - target,
    })
}

/// Wednesday to Friday trade the current week; Monday and Tuesday trade the next.
/// NIFTY weeklies expire on Tuesday, or on Monday when Tuesday is a holiday.
pub fn expiry_ok(settings: &Settings, entry_at: NaiveDateTime, expiry: NaiveDate) -> bool {
    let days = (expiry - entry_at.date()).num_days();
    match entry_at.weekday() {
        Weekday::Mon => (6..=8).contains(&days),
        Weekday::Tue => {
            let before_11 = entry_at.time() < NaiveTime::from_hms_opt(11, 0, 0).expect("valid time");
            (6..=8).contains(&days) || (settings.tuesday_current_week && days == 0 && before_11)
        }
        _ => (0..=6).contains(&days),
    }
}

pub fn rule_breaks(settings: &Settings, trades: &[Trade], flows: &[CashFlow], trade: &Trade) -> Vec<Break> {
    let t = &trade.input;
    let mut out = Vec::new();
    let mut check = |broken: bool, what: Break| {
        if broken {
            out.push(what);
        }
    };

    check(t.stop_premium.is_none(), Break::NoStop);
    check(t.lots > settings.max_lots, Break::TooManyLots);
    check(planned_risk(settings, t).is_some_and(|r| r > trade.one_r), Break::RiskTooHigh);
    let stop = index_stop_points(t);
    check(stop.is_some_and(|s| s > settings.max_index_stop), Break::IndexStopTooWide);
    check(
        stop.zip(index_target_points(t))
            .is_some_and(|(s, target)| (target as f64) < s as f64 * settings.min_reward_ratio),
        Break::TargetTooClose,
    );
    check(
        t.setup != Setup::OpeningRange && t.rules.contains(&Some(false)),
        Break::EntryRulesNotMet,
    );
    check(!in_entry_window(t.entry_at), Break::OutsideWindow);
    check(!expiry_ok(settings, t.entry_at, t.expiry), Break::WrongExpiry);
    check(t.moneyness == Moneyness::Other, Break::WrongStrike);
    let last_exit = t.entry_at.date().and_hms_opt(15, 10, 59).expect("valid time");
    check(t.exit_at.is_some_and(|x| x > last_exit), Break::ExitedLate);

    if t.mode == Mode::Live && trade.void_reason.is_none() {
        check(t.setup == Setup::OpeningRange, Break::PaperOnlySetup);
        for block in day_status(settings, trades, flows, t.entry_at, Some(trade)).blocks {
            check(
                true,
                match block {
                    Block::PaperOnly => Break::DuringPaperOnly,
                    Block::WeekLoss => Break::AfterWeekLoss,
                    Block::DayLoss => Break::AfterDayLoss,
                    Block::DayProfit => Break::AfterDayProfit,
                    Block::MaxBuys => Break::TooManyBuys,
                    Block::OpenTrade => Break::AddedToOpenTrade,
                },
            );
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrialSummary {
    pub taken: i64,
    pub closed: i64,
    pub planned: i64,
    pub wins: i64,
    pub net: Paise,
    pub average_r: Option<f64>,
    /// Closed trades that broke no rule, with everything recorded that is needed to know that.
    pub clean: i64,
}

/// Whether the entry rules were all answered and the index levels noted. Without them a trade can't
/// count as clean, or leaving the form blank would look like discipline.
pub fn fully_noted(t: &TradeInput) -> bool {
    t.rules.iter().all(Option::is_some) && index_stop_points(t).is_some() && index_target_points(t).is_some()
}

pub fn trial_summary(settings: &Settings, trades: &[Trade], flows: &[CashFlow]) -> TrialSummary {
    let taken: Vec<&Trade> = trades
        .iter()
        .filter(|t| t.is_live() && t.input.entry_at.date() >= settings.trial_start)
        .collect();
    let closed: Vec<&&Trade> = taken.iter().filter(|t| !t.is_open()).collect();
    let nets: Vec<Paise> = closed.iter().filter_map(|t| t.net(settings)).collect();
    let total_r: f64 = closed.iter().filter_map(|t| t.result_r(settings)).sum();
    TrialSummary {
        taken: taken.len() as i64,
        closed: closed.len() as i64,
        planned: settings.trial_trades,
        wins: nets.iter().filter(|n| **n > 0).count() as i64,
        net: nets.iter().sum(),
        average_r: (!closed.is_empty()).then(|| total_r / closed.len() as f64),
        clean: closed.iter().filter(|t| fully_noted(&t.input) && rule_breaks(settings, trades, flows, t).is_empty()).count() as i64,
    }
}
