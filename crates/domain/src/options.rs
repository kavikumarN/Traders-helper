//! Figures worked out from an option chain. Alice Blue sends no implied volatility or Greeks, so they
//! come from the Black-76 formula, using the forward price that the calls and puts imply together.

use chrono::NaiveDateTime;
use serde::Serialize;

use crate::Paise;

const MINUTES_PER_YEAR: f64 = 365.0 * 24.0 * 60.0;
const LOWEST_VOLATILITY: f64 = 0.01;
const HIGHEST_VOLATILITY: f64 = 3.0;

/// One option in a chain, as the broker reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OptionPrice {
    pub last: Paise,
    pub previous_close: Paise,
    pub oi: i64,
    pub previous_oi: i64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrikePrices {
    pub strike: i64,
    pub ce: OptionPrice,
    pub pe: OptionPrice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Buildup {
    /// Price up, open interest up.
    LongBuildup,
    /// Price down, open interest up.
    ShortBuildup,
    /// Price up, open interest down.
    ShortCovering,
    /// Price down, open interest down.
    LongUnwinding,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OptionView {
    pub last: Paise,
    /// Change since yesterday's close.
    pub change: Option<Paise>,
    pub oi: i64,
    pub oi_change: i64,
    pub buildup: Option<Buildup>,
    /// A yearly fraction: 0.12 is 12%.
    pub volatility: Option<f64>,
    pub delta: Option<f64>,
    /// Premium lost in one calendar day if nothing else changes, in paise.
    pub daily_decay: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StrikeView {
    pub strike: i64,
    pub ce: OptionView,
    pub pe: OptionView,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChainView {
    /// The Nifty level at expiry that calls and puts agree on.
    pub forward: Option<Paise>,
    pub atm: Option<i64>,
    pub strikes: Vec<StrikeView>,
    /// Put open interest divided by call open interest, over the strikes shown.
    pub put_call_ratio: Option<f64>,
    /// The strike where option buyers together would be paid least at expiry.
    pub max_pain: Option<i64>,
    pub most_call_oi: Option<i64>,
    pub most_put_oi: Option<i64>,
}

fn density(x: f64) -> f64 {
    (-x * x / 2.0).exp() / std::f64::consts::TAU.sqrt()
}

/// The normal distribution, correct to 7 decimals (Abramowitz and Stegun, 26.2.17).
fn normal(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.231_641_9 * x.abs());
    let sum = [0.319_381_53, -0.356_563_782, 1.781_477_937, -1.821_255_978, 1.330_274_429];
    let tail = density(x) * sum.iter().rev().fold(0.0, |total, c| (total + c) * t);
    if x >= 0.0 { 1.0 - tail } else { tail }
}

fn d1(forward: f64, strike: f64, years: f64, volatility: f64) -> f64 {
    let spread = volatility * years.sqrt();
    (forward / strike).ln() / spread + spread / 2.0
}

fn call_price(forward: f64, strike: f64, years: f64, volatility: f64) -> f64 {
    let d1 = d1(forward, strike, years, volatility);
    forward * normal(d1) - strike * normal(d1 - volatility * years.sqrt())
}

/// The volatility that gives this call price, found by halving the range.
fn call_volatility(price: f64, forward: f64, strike: f64, years: f64) -> Option<f64> {
    let (mut low, mut high) = (LOWEST_VOLATILITY, HIGHEST_VOLATILITY);
    let at = |volatility| call_price(forward, strike, years, volatility);
    // Outside these prices no volatility fits: the quote is stale, or it is all intrinsic value.
    if years <= 0.0 || price <= at(low) || price >= at(high) {
        return None;
    }
    for _ in 0..50 {
        let middle = (low + high) / 2.0;
        if at(middle) < price { low = middle } else { high = middle }
    }
    Some((low + high) / 2.0)
}

fn buildup(option: &OptionPrice) -> Option<Buildup> {
    if option.previous_close == 0 || option.previous_oi == 0 {
        return None;
    }
    let (price, oi) = (option.last - option.previous_close, option.oi - option.previous_oi);
    match (price.signum(), oi.signum()) {
        (1, 1) => Some(Buildup::LongBuildup),
        (-1, 1) => Some(Buildup::ShortBuildup),
        (1, -1) => Some(Buildup::ShortCovering),
        (-1, -1) => Some(Buildup::LongUnwinding),
        _ => None,
    }
}

fn view(option: &OptionPrice, call: bool, strike: i64, forward: Option<f64>, years: f64) -> OptionView {
    let strike = strike as f64 * 100.0;
    // Put-call parity turns a put into the call at the same strike.
    let fitted = forward.filter(|_| option.last > 0).and_then(|f| {
        let as_call = option.last as f64 + if call { 0.0 } else { f - strike };
        let volatility = call_volatility(as_call, f, strike, years)?;
        Some((f, volatility, d1(f, strike, years, volatility)))
    });
    OptionView {
        last: option.last,
        change: (option.previous_close > 0).then_some(option.last - option.previous_close),
        oi: option.oi,
        oi_change: option.oi - option.previous_oi,
        buildup: buildup(option),
        volatility: fitted.map(|(_, v, _)| v),
        delta: fitted.map(|(.., d)| if call { normal(d) } else { normal(d) - 1.0 }),
        daily_decay: fitted.map(|(f, v, d)| f * density(d) * v / (2.0 * years.sqrt()) / 365.0),
    }
}

/// `strikes` must be in order. `spot` picks the ATM strike, as in the rule checker: the forward can sit
/// a strike higher when expiry is days away. `now` is when the prices were true, and `expiry` when trading ends.
pub fn chain_view(
    strikes: &[StrikePrices],
    spot: Option<Paise>,
    now: NaiveDateTime,
    expiry: NaiveDateTime,
) -> ChainView {
    let years = (expiry - now).num_minutes() as f64 / MINUTES_PER_YEAR;
    // Calls and puts are closest in price at the forward, where both trade the most.
    let middle = strikes
        .iter()
        .filter(|s| s.ce.last > 0 && s.pe.last > 0)
        .min_by_key(|s| (s.ce.last - s.pe.last).abs());
    let forward = middle.map(|s| s.strike * 100 + s.ce.last - s.pe.last);
    let nearest = |level: Paise| {
        strikes.iter().map(|s| s.strike).min_by_key(|k| ((k * 100 - level).abs(), std::cmp::Reverse(*k)))
    };
    let atm = spot.or(forward).and_then(nearest);
    let total = |side: fn(&StrikePrices) -> i64| strikes.iter().map(side).sum::<i64>();
    let (calls, puts) = (total(|s| s.ce.oi), total(|s| s.pe.oi));
    let paid_at = |level: i64| -> i64 {
        strikes.iter().map(|s| (level - s.strike).max(0) * s.ce.oi + (s.strike - level).max(0) * s.pe.oi).sum()
    };
    let most = |side: fn(&StrikePrices) -> i64| {
        strikes.iter().filter(|s| side(s) > 0).max_by_key(|s| side(s)).map(|s| s.strike)
    };
    ChainView {
        forward,
        atm,
        put_call_ratio: (calls > 0).then(|| puts as f64 / calls as f64),
        max_pain: strikes.iter().map(|s| s.strike).min_by_key(|k| paid_at(*k)).filter(|_| calls + puts > 0),
        most_call_oi: most(|s| s.ce.oi),
        most_put_oi: most(|s| s.pe.oi),
        strikes: strikes
            .iter()
            .map(|s| StrikeView {
                strike: s.strike,
                ce: view(&s.ce, true, s.strike, forward.map(|f| f as f64), years),
                pe: view(&s.pe, false, s.strike, forward.map(|f| f as f64), years),
            })
            .collect(),
    }
}
