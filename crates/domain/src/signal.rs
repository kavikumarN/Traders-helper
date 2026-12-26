//! The five live entry rules, checked for CE and PE on closed candles.

use chrono::{Duration, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};

use crate::{
    Candle, ExitReason, Moneyness, Paise, Settings, Side, Study, Trade, expiry_ok, in_entry_window, largest_stop,
};

/// A pullback has to touch its line within this many candles.
const PULLBACK_BARS: usize = 6;
/// Coming this close to EMA 21 or VWAP counts as a touch.
const TOUCH: f64 = 5_00.0;
/// The stop sits this far beyond the pullback.
const STOP_BUFFER: Paise = 1_00;
/// A signal can be taken during this many candles after it.
const VALID_FOR: i64 = 2;
const EVENT_GAP: i64 = 30;
const STRIKE_STEP: i64 = 50;
const BAR: i64 = 5;

/// The next levels on the trader's chart. The target comes from these, never from a guess.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Levels {
    pub resistance: Option<Paise>,
    pub support: Option<Paise>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SideCheck {
    pub side: Side,
    /// Answers to the five rules in order. `None` means there isn't enough to tell.
    pub rules: [Option<bool>; 5],
    pub index_stop: Option<Paise>,
    pub stop_points: Option<Paise>,
    pub target: Option<Paise>,
    pub target_points: Option<Paise>,
}

impl SideCheck {
    pub fn passes(&self) -> bool {
        self.rules.iter().all(|r| *r == Some(true))
    }
}

/// How far `price` is beyond `from` in the direction this side profits from.
fn beyond(side: Side, price: Paise, from: Paise) -> Paise {
    match side {
        Side::Ce => price - from,
        Side::Pe => from - price,
    }
}

/// The worst price of a candle for this side.
fn adverse(side: Side, candle: &Candle) -> Paise {
    match side {
        Side::Ce => candle.low,
        Side::Pe => candle.high,
    }
}

/// Entry rule 3: a touch of EMA 21 or VWAP, no close beyond EMA 50 since, then the first close back
/// beyond EMA 9.
fn pullback(study: &Study, i: usize, side: Side) -> Option<bool> {
    let from = i.checked_sub(PULLBACK_BARS - 1)?;
    let close_beyond = |k: usize, line: f64| match side {
        Side::Ce => study.candles[k].close as f64 > line,
        Side::Pe => (study.candles[k].close as f64) < line,
    };
    let touches = |k: usize, line: Option<f64>| {
        let bar = &study.candles[k];
        line.is_some_and(|l| bar.low as f64 <= l + TOUCH && bar.high as f64 >= l - TOUCH)
    };
    study.vwap[i]?;
    study.ema50[from]?;
    let Some(touch) = (from..=i).rev().find(|k| touches(*k, study.ema21[*k]) || touches(*k, study.vwap[*k])) else {
        return Some(false);
    };
    let held = (touch..=i).all(|k| close_beyond(k, study.ema50[k].unwrap_or_default()));
    let first_back = (touch..i).all(|k| !close_beyond(k, study.ema9[k].unwrap_or_default()));
    Some(held && first_back && close_beyond(i, study.ema9[i]?))
}

/// Checks one side as candle `i` closes.
pub fn check_side(
    study: &Study,
    i: usize,
    side: Side,
    levels: Levels,
    settings: &Settings,
    risk_limit: Paise,
) -> SideCheck {
    let candle = &study.candles[i];
    let recent = &study.candles[(i + 1).saturating_sub(PULLBACK_BARS)..=i];
    let extreme = recent.iter().map(|c| adverse(side, c)).min_by_key(|p| beyond(side, *p, 0));
    let index_stop = extreme.map(|p| match side {
        Side::Ce => p - STOP_BUFFER,
        Side::Pe => p + STOP_BUFFER,
    });
    let stop_points = index_stop.map(|s| beyond(side, candle.close, s));
    let target = match side {
        Side::Ce => levels.resistance,
        Side::Pe => levels.support,
    };
    let target_points = target.map(|t| beyond(side, t, candle.close));
    // The rule allows 30 points, but a stop that risks more than the limit is still too wide.
    let widest = largest_stop(settings, risk_limit, 1, Moneyness::Atm)
        .map_or(settings.max_index_stop, |s| s.index_stop.min(settings.max_index_stop));
    let stop_fits = stop_points.map(|s| s <= widest);
    let far_enough = target_points.zip(stop_points).map(|(t, s)| t as f64 >= s as f64 * settings.min_reward_ratio);
    let fifth = match (stop_fits, far_enough) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    };
    SideCheck {
        side,
        rules: [
            Some(in_entry_window(candle.time + Duration::minutes(BAR))),
            study.trend(i, side),
            pullback(study, i, side),
            study.busy(i),
            fifth,
        ],
        index_stop,
        stop_points,
        target,
        target_points,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Signal {
    pub side: Side,
    /// The candle that completed the setup.
    pub time: NaiveDateTime,
    /// Buy only if Nifty trades beyond this price.
    pub trigger: Paise,
    pub enter_before: NaiveDateTime,
    pub index_stop: Paise,
    pub target: Paise,
    pub atm_strike: i64,
    pub itm_strike: i64,
    /// Expected premium loss at the index stop, from the assumed deltas.
    pub atm_premium_stop: Paise,
    pub itm_premium_stop: Paise,
    pub expiry: Option<NaiveDate>,
}

/// The newest signal that can still be taken at `now`.
pub fn live_signal(
    study: &Study,
    now: NaiveDateTime,
    levels: Levels,
    settings: &Settings,
    risk_limit: Paise,
    expiries: &[NaiveDate],
) -> Option<Signal> {
    let last = study.candles.len().checked_sub(1)?;
    (last.saturating_sub(VALID_FOR as usize - 1)..=last).rev().find_map(|i| {
        let candle = &study.candles[i];
        let enter_before = candle.time + Duration::minutes(BAR * (1 + VALID_FOR));
        if now >= enter_before || !in_entry_window(now) {
            return None;
        }
        [Side::Ce, Side::Pe].into_iter().find_map(|side| {
            let check = check_side(study, i, side, levels, settings, risk_limit);
            let (index_stop, points) = (check.index_stop?, check.stop_points?);
            // A later close beyond the stop ends the idea before it starts.
            let alive = study.candles[i + 1..].iter().all(|c| beyond(side, c.close, index_stop) > 0);
            if !check.passes() || !alive {
                return None;
            }
            let atm_strike = (candle.close + STRIKE_STEP * 50) / (STRIKE_STEP * 100) * STRIKE_STEP;
            Some(Signal {
                side,
                time: candle.time,
                trigger: match side {
                    Side::Ce => candle.high,
                    Side::Pe => candle.low,
                },
                enter_before,
                index_stop,
                target: check.target?,
                atm_strike,
                itm_strike: atm_strike - beyond(side, STRIKE_STEP, 0),
                atm_premium_stop: (points as f64 * settings.delta_atm) as Paise,
                itm_premium_stop: (points as f64 * settings.delta_itm1) as Paise,
                expiry: expiries.iter().copied().find(|day| expiry_ok(settings, now, *day)),
            })
        })
    })
}

/// True within 30 minutes of a scheduled event.
pub fn near_event(now: NaiveDateTime, event: NaiveDateTime) -> bool {
    (now - event).num_seconds().abs() <= EVENT_GAP * 60
}

/// Exit rules an open trade has already met, judged on the index only. The premium isn't checked, so
/// "four candles" compares closes with the index level at entry.
pub fn due_exits(trade: &Trade, closed: &[Candle], now: NaiveDateTime) -> Vec<ExitReason> {
    let t = &trade.input;
    let since: Vec<&Candle> = closed.iter().filter(|c| c.time + Duration::minutes(BAR) > t.entry_at).collect();
    let mut due = Vec::new();
    if t.index_stop.is_some_and(|stop| since.iter().any(|c| beyond(t.side, c.close, stop) <= 0)) {
        due.push(ExitReason::IndexClose);
    }
    let best = |c: &Candle| match t.side {
        Side::Ce => c.high,
        Side::Pe => c.low,
    };
    if t.index_target.is_some_and(|target| since.iter().any(|c| beyond(t.side, best(c), target) >= 0)) {
        due.push(ExitReason::Target);
    }
    if since.len() >= 4 && t.index_entry.is_some_and(|e| since[..4].iter().all(|c| beyond(t.side, c.close, e) <= 0)) {
        due.push(ExitReason::FourCandles);
    }
    let last_exit = t.entry_at.date().and_hms_opt(15, 10, 0).expect("valid time");
    if now >= last_exit {
        due.push(ExitReason::TimeExit);
    }
    due
}
