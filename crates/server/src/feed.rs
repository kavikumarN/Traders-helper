//! Collects market data while the app is open: one-minute candles for both indices, the 50 Nifty
//! stocks and the Bank Nifty heavyweights, plus an option chain every minute.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration as StdDuration,
};

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Weekday};
use domain::{Candle, Paise};
use serde::Serialize;

use crate::{
    App,
    alice::{Leg, Segment, Strike},
    error::AppError,
    market::{NIFTY, STOCKS},
};

pub const NIFTY_INDEX: &str = "NIFTY 50";
pub const BANK_INDEX: &str = "NIFTY BANK";
pub const INDICES: [(&str, &str); 2] = [(NIFTY_INDEX, "26000"), (BANK_INDEX, "26009")];

/// The Nifty 50 since 30 September 2026, when BSE replaced Wipro. Their volumes add up to the
/// index volume that TradingView shows, so this list has to follow every index change.
pub const NIFTY_50: [&str; 50] = [
    "ADANIENT", "ADANIPORTS", "APOLLOHOSP", "ASIANPAINT", "AXISBANK", "BAJAJ-AUTO", "BAJAJFINSV", "BAJFINANCE", "BEL",
    "BHARTIARTL", "BSE", "CIPLA", "COALINDIA", "DRREDDY", "EICHERMOT", "ETERNAL", "GRASIM", "HCLTECH", "HDFCBANK",
    "HDFCLIFE", "HINDALCO", "HINDUNILVR", "ICICIBANK", "INDIGO", "INFY", "ITC", "JIOFIN", "JSWSTEEL", "KOTAKBANK", "LT",
    "M&M", "MARUTI", "MAXHEALTH", "NESTLEIND", "NTPC", "ONGC", "POWERGRID", "RELIANCE", "SBILIFE", "SBIN", "SHRIRAMFIN",
    "SUNPHARMA", "TATACONSUM", "TATASTEEL", "TCS", "TECHM", "TITAN", "TMPV", "TRENT", "ULTRACEMCO",
];

/// How far back the first download goes.
const HISTORY: i64 = 21;
const CHAIN_AGE: Duration = Duration::seconds(30);
/// Asking for a little that is already saved repairs any minute that was missed.
const OVERLAP: i64 = 60;

#[derive(Default)]
struct State {
    contracts: Option<(NaiveDate, HashMap<String, String>, Option<i64>)>,
    expiries: Vec<(NaiveDate, String)>,
    chains: HashMap<NaiveDate, (NaiveDateTime, Vec<Strike>)>,
    last: Option<HashMap<String, NaiveDateTime>>,
    daily: HashMap<String, (NaiveDateTime, Vec<Candle>)>,
    problem: Option<String>,
    checked_at: Option<NaiveDateTime>,
}

#[derive(Clone, Default)]
pub struct Feed {
    state: Arc<Mutex<State>>,
    /// Held while collecting, so a login and the timer can't both download the same candles.
    busy: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Debug, Serialize)]
pub struct Health {
    market_open: bool,
    last_candle: Option<NaiveDateTime>,
    /// True when the market should be open but no new candle has arrived.
    stale: bool,
    /// Nifty stocks whose candles don't reach as far as the index's.
    behind: Vec<&'static str>,
    option_minutes_today: i64,
    lot_size: Option<i64>,
    checked_at: Option<NaiveDateTime>,
    problem: Option<String>,
}

/// Regular trading hours. Market holidays aren't known here.
pub fn market_open(now: NaiveDateTime) -> bool {
    let minute = now.hour() * 60 + now.minute();
    !matches!(now.weekday(), Weekday::Sat | Weekday::Sun) && (9 * 60 + 15..15 * 60 + 30).contains(&minute)
}

pub fn in_session(time: NaiveDateTime) -> bool {
    market_open(time)
}

/// The start of the current minute. Candles from here on haven't closed.
fn this_minute(now: NaiveDateTime) -> NaiveDateTime {
    now - Duration::seconds(now.second().into()) - Duration::nanoseconds(now.nanosecond().into())
}

/// The last minute that should have closed by now, on the latest weekday session.
fn last_expected(now: NaiveDateTime) -> NaiveDateTime {
    let mut minute = this_minute(now) - Duration::minutes(1);
    while !in_session(minute) {
        minute = if minute.time() > NaiveTime::from_hms_opt(15, 29, 0).expect("valid time") {
            minute.date().and_hms_opt(15, 29, 0).expect("valid time")
        } else {
            (minute.date() - Duration::days(1)).and_hms_opt(15, 29, 0).expect("valid time")
        };
    }
    minute
}

impl Feed {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// NIFTY option expiries still to come, nearest first.
    pub fn expiries(&self) -> Vec<NaiveDate> {
        self.state().expiries.iter().map(|(day, _)| *day).collect()
    }

    /// Daily candles, once the collector has loaded them.
    pub fn daily(&self, symbol: &str) -> Vec<Candle> {
        self.state().daily.get(symbol).map(|(_, candles)| candles.clone()).unwrap_or_default()
    }

    pub fn token(&self, symbol: &str) -> Option<String> {
        self.state().contracts.as_ref()?.1.get(symbol).cloned()
    }

    /// The option chain for one expiry, no more than half a minute old.
    pub async fn chain(
        &self,
        app: &App,
        expiry: NaiveDate,
        now: NaiveDateTime,
    ) -> Result<(NaiveDateTime, Vec<Strike>), AppError> {
        let (saved, name) = {
            let state = self.state();
            let name = state.expiries.iter().find(|(day, _)| *day == expiry).map(|(_, name)| name.clone());
            (state.chains.get(&expiry).filter(|(at, _)| now - *at < CHAIN_AGE).cloned(), name)
        };
        if let Some(saved) = saved {
            return Ok(saved);
        }
        let strikes = app.alice.option_chain(&name.ok_or(AppError::NotFound)?, now.date()).await?;
        self.state().chains.insert(expiry, (now, strikes.clone()));
        Ok((now, strikes))
    }

    /// NIFTY's lot size in today's contract file.
    pub fn lot_size(&self) -> Option<i64> {
        self.state().contracts.as_ref()?.2
    }

    pub fn last_candle(&self, symbol: &str) -> Option<NaiveDateTime> {
        self.state().last.as_ref()?.get(symbol).copied()
    }
}

/// Runs until the app stops. It wakes just after each minute ends.
pub async fn collect(app: App) {
    loop {
        if app.alice.is_connected((app.clock)().date()) {
            tick(&app).await;
        }
        let now = (app.clock)();
        // Three seconds gives the last candle of a minute time to be published.
        let wait = 63 - i64::from(now.second());
        tokio::time::sleep(StdDuration::from_secs(wait.clamp(1, 63) as u64)).await;
    }
}

/// One round of collection. A failure is kept for the status panel and tried again next minute.
pub async fn tick(app: &App) {
    let _busy = app.feed.busy.lock().await;
    let now = (app.clock)();
    let result = round(app, now).await;
    let mut state = app.feed.state();
    state.checked_at = Some(now);
    state.problem = result.err().map(|error| {
        tracing::warn!(%error, "market data round failed");
        error.to_string()
    });
}

async fn round(app: &App, now: NaiveDateTime) -> Result<(), AppError> {
    let today = now.date();
    let ready = app.feed.state().contracts.as_ref().is_some_and(|(day, ..)| *day == today);
    if !ready {
        let tokens = app.alice.stock_tokens().await?;
        // The lot size is only a cross-check, so its absence doesn't stop the data.
        let lot = app.alice.nifty_lot_size().await.unwrap_or_default();
        let mut state = app.feed.state();
        state.expiries.clear();
        state.chains.clear();
        state.contracts = Some((today, tokens, lot));
    }
    if app.feed.state().last.is_none() {
        let last = app.with(|s| s.last_minutes()).await?;
        app.feed.state().last = Some(last);
    }

    let mut missing = Vec::new();
    let mut failures = Vec::new();
    for (symbol, token) in INDICES {
        sync(app, Segment::Index, symbol, token, now).await?;
    }
    // Option data is separate from the candles, so a failure here mustn't hold them up.
    if let Err(error) = options(app, now).await {
        failures.push(format!("Option chain: {error}"));
    }
    for symbol in watched() {
        // Stock volume is needed when a 5-minute candle closes, or to catch up.
        let last = app.feed.last_candle(symbol);
        let due = last.is_none_or(|at| Candle::bucket(5, at + Duration::minutes(1)) < Candle::bucket(5, this_minute(now)));
        if !due {
            continue;
        }
        match app.feed.token(symbol) {
            Some(token) => match sync(app, Segment::Stock, symbol, &token, now).await {
                // One bad share shouldn't stop the rest, but several in a row means Alice Blue is down.
                Err(AppError::Upstream(message)) if failures.len() < 4 => failures.push(format!("{symbol}: {message}")),
                result => result?,
            },
            None => missing.push(symbol),
        }
    }
    for stock in STOCKS {
        let fresh = app.feed.state().daily.get(stock.symbol).is_some_and(|(at, _)| now - *at < Duration::hours(1));
        if !fresh && let Some(token) = app.feed.token(stock.symbol) {
            let candles = app.alice.days(Segment::Stock, &token, today).await?;
            app.feed.state().daily.insert(stock.symbol.into(), (now, candles));
        }
    }
    if !missing.is_empty() {
        failures.push(format!("Alice Blue doesn't list {}.", missing.join(", ")));
    }
    if failures.is_empty() { Ok(()) } else { Err(AppError::Upstream(failures.join(" "))) }
}

fn watched() -> impl Iterator<Item = &'static str> {
    NIFTY_50.into_iter().chain(STOCKS.iter().filter(|s| !s.is_in(NIFTY)).map(|s| s.symbol))
}

async fn sync(
    app: &App,
    segment: Segment,
    symbol: &'static str,
    token: &str,
    now: NaiveDateTime,
) -> Result<(), AppError> {
    let expected = last_expected(now);
    let last = app.feed.last_candle(symbol);
    if last.is_some_and(|at| at >= expected) {
        return Ok(());
    }
    let from = last.map_or(now - Duration::days(HISTORY), |at| at - Duration::minutes(OVERLAP));
    let mut candles = app.alice.minutes(segment, token, from, now).await?;
    let current = this_minute(now);
    candles.retain(|c| c.time < current && in_session(c.time));
    let Some(newest) = candles.last().map(|c| c.time) else {
        return Ok(());
    };
    app.with(move |store| store.save_minutes(symbol, &candles)).await?;
    let mut state = app.feed.state();
    let saved = state.last.get_or_insert_default().entry(symbol.into()).or_insert(newest);
    *saved = newest.max(*saved);
    Ok(())
}

async fn options(app: &App, now: NaiveDateTime) -> Result<(), AppError> {
    if app.feed.state().expiries.is_empty() {
        let expiries = app.alice.expiries(now.date()).await?;
        app.feed.state().expiries = expiries;
    }
    if market_open(now) { save_chains(app, now).await } else { Ok(()) }
}

async fn save_chains(app: &App, now: NaiveDateTime) -> Result<(), AppError> {
    let expiries = app.feed.state().expiries.clone();
    for (expiry, _) in expiries.into_iter().take(2) {
        let (_, strikes) = app.feed.chain(app, expiry, now).await?;
        if strikes.is_empty() {
            continue;
        }
        let body = serde_json::to_string(&slim(&strikes)).map_err(|e| AppError::Internal(e.to_string()))?;
        app.with(move |store| store.save_option_snapshot(this_minute(now), expiry, &body)).await?;
    }
    Ok(())
}

/// Strike, then price and open interest for the call and the put.
fn slim(strikes: &[Strike]) -> Vec<(i64, Paise, i64, Paise, i64)> {
    let part = |leg: &Leg| (leg.last, leg.oi);
    strikes.iter().map(|s| (s.strike, part(&s.ce).0, part(&s.ce).1, part(&s.pe).0, part(&s.pe).1)).collect()
}

pub async fn health(app: &App) -> Result<Health, AppError> {
    let now = (app.clock)();
    let option_minutes_today = app.with(move |s| s.option_snapshot_count(now.date())).await?;
    let state = app.feed.state();
    let last = |symbol: &str| state.last.as_ref().and_then(|l| l.get(symbol)).copied();
    let last_candle = last(NIFTY_INDEX);
    let bucket = |at: NaiveDateTime| Candle::bucket(5, at + Duration::minutes(1));
    Ok(Health {
        market_open: market_open(now),
        last_candle,
        stale: market_open(now)
            && now - now.date().and_hms_opt(9, 15, 0).expect("valid time") > Duration::minutes(4)
            && last_candle.is_none_or(|at| now - at > Duration::minutes(4)),
        behind: match last_candle {
            Some(index) => {
                NIFTY_50.into_iter().filter(|s| last(s).is_none_or(|at| bucket(at) < bucket(index))).collect()
            }
            None => vec![],
        },
        option_minutes_today,
        lot_size: state.contracts.as_ref().and_then(|(.., lot)| *lot),
        checked_at: state.checked_at,
        problem: state.problem.clone(),
    })
}
