//! Stock prices and charts. Until Alice Blue is set up, every price is generated.
//! Responses carry `source`, and the web app labels anything that isn't live.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Weekday};
use domain::{Candle, Paise, ema, vwap};
use serde::{Deserialize, Serialize};

use crate::{App, alice::Segment, error::AppError, feed::{BANK_INDEX, INDICES, NIFTY_INDEX}};

pub struct Stock {
    pub symbol: &'static str,
    pub name: &'static str,
    /// The phrase that finds this company in news headlines.
    pub news_phrase: &'static str,
    /// Each index this stock is a heavyweight of, with its weight in percent.
    pub weights: &'static [(&'static str, f64)],
}

impl Stock {
    pub fn is_in(&self, index: &str) -> bool {
        self.weights.iter().any(|(name, _)| *name == index)
    }
}

pub const NIFTY: &str = "NIFTY";
pub const BANK: &str = "BANKNIFTY";
const INDEX_NAMES: [(&str, &str); 2] = [(NIFTY, NIFTY_INDEX), (BANK, BANK_INDEX)];

macro_rules! stocks {
    ($($symbol:literal, $name:literal, $phrase:literal, [$($index:ident $weight:literal),+];)+) => {
        &[$(Stock { symbol: $symbol, name: $name, news_phrase: $phrase, weights: &[$(($index, $weight)),+] }),+]
    };
}

/// The date of the NSE factsheets that the weights below come from. NSE prints new ones monthly.
pub const WEIGHTS_FROM: &str = "2026-11-30";

/// The ten largest stocks of each index.
pub const STOCKS: &[Stock] = stocks![
    "HDFCBANK", "HDFC Bank", "HDFC Bank", [NIFTY 11.09, BANK 19.36];
    "ICICIBANK", "ICICI Bank", "ICICI Bank", [NIFTY 9.99, BANK 15.25];
    "RELIANCE", "Reliance Industries", "Reliance Industries", [NIFTY 7.65];
    "BHARTIARTL", "Bharti Airtel", "Bharti Airtel", [NIFTY 5.40];
    "LT", "Larsen & Toubro", "Larsen Toubro", [NIFTY 4.07];
    "SBIN", "State Bank of India", "State Bank of India", [NIFTY 3.98, BANK 10.16];
    "INFY", "Infosys", "Infosys", [NIFTY 3.46];
    "AXISBANK", "Axis Bank", "Axis Bank", [NIFTY 3.31, BANK 9.62];
    "KOTAKBANK", "Kotak Mahindra Bank", "Kotak Mahindra Bank", [NIFTY 3.12, BANK 10.55];
    "M&M", "Mahindra & Mahindra", "Mahindra", [NIFTY 2.59];
    "FEDERALBNK", "Federal Bank", "Federal Bank", [BANK 6.58];
    "INDUSINDBK", "IndusInd Bank", "IndusInd Bank", [BANK 4.42];
    "IDFCFIRSTB", "IDFC First Bank", "IDFC First Bank", [BANK 4.18];
    "AUBANK", "AU Small Finance Bank", "AU Small Finance Bank", [BANK 4.14];
    "BANKBARODA", "Bank of Baroda", "Bank of Baroda", [BANK 3.72];
];

pub fn find(symbol: &str) -> Option<&'static Stock> {
    STOCKS.iter().find(|s| s.symbol == symbol)
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Sample,
    Live,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Interval {
    #[serde(rename = "5m")]
    FiveMinutes,
    #[serde(rename = "1d")]
    Day,
}

#[derive(Serialize)]
pub struct Quote {
    symbol: &'static str,
    name: &'static str,
    parts: Vec<Part>,
    time: NaiveDateTime,
    last: Paise,
    previous_close: Paise,
    open: Paise,
    high: Paise,
    low: Paise,
    volume: i64,
    vwap: Option<f64>,
    /// Missing until the past year has loaded.
    year_high: Option<Paise>,
    year_low: Option<Paise>,
}

/// How much one stock has moved an index today.
#[derive(Serialize)]
struct Part {
    index: &'static str,
    weight: f64,
    /// Index points in paise. Missing when the index price is.
    points: Option<f64>,
}

#[derive(Clone, Serialize)]
struct IndexQuote {
    index: &'static str,
    last: Paise,
    previous_close: Paise,
}

#[derive(Serialize)]
pub struct Quotes {
    source: Source,
    weights_from: &'static str,
    indices: Vec<IndexQuote>,
    quotes: Vec<Quote>,
}

#[derive(Serialize)]
pub struct Chart {
    source: Source,
    candles: Vec<Candle>,
    ema9: Vec<Option<f64>>,
    ema21: Vec<Option<f64>>,
    ema50: Vec<Option<f64>>,
    /// Only on intraday charts, because VWAP restarts every day.
    pub vwap: Option<Vec<Option<f64>>>,
}

const SESSIONS: usize = 250;
const CHART_SESSIONS: usize = 5;
const BARS_PER_SESSION: i64 = 75;

pub async fn quotes(app: &App) -> Result<Quotes, AppError> {
    if app.alice.is_set_up() { live_quotes(app).await } else { Ok(sample_quotes((app.clock)())) }
}

/// Weight times the stock's percent change, applied to the index's previous close. It's an estimate,
/// because weights drift a little every day after the factsheet.
fn parts(stock: &Stock, last: Paise, previous_close: Paise, indices: &[IndexQuote]) -> Vec<Part> {
    let change = (last - previous_close) as f64 / previous_close as f64;
    let part = |&(index, weight): &(&'static str, f64)| Part {
        index,
        weight,
        points: indices
            .iter()
            .find(|i| i.index == index && previous_close > 0)
            .map(|i| weight / 100.0 * change * i.previous_close as f64),
    };
    stock.weights.iter().map(part).collect()
}

fn sample_quotes(now: NaiveDateTime) -> Quotes {
    let indices: Vec<IndexQuote> = INDEX_NAMES
        .iter()
        .filter_map(|(index, name)| {
            let days = Candle::daily(&sample_candles(name, now.date()));
            let [.., previous, today] = days.as_slice() else { return None };
            Some(IndexQuote { index, last: today.close, previous_close: previous.close })
        })
        .collect();
    Quotes {
        source: Source::Sample,
        weights_from: WEIGHTS_FROM,
        quotes: STOCKS.iter().filter_map(|s| quote(s, now, &indices)).collect(),
        indices,
    }
}

fn quote(stock: &Stock, now: NaiveDateTime, indices: &[IndexQuote]) -> Option<Quote> {
    let candles = sample_candles(stock.symbol, now.date());
    let days = Candle::daily(&candles);
    let [.., previous, today] = days.as_slice() else { return None };
    Some(Quote {
        symbol: stock.symbol,
        name: stock.name,
        parts: parts(stock, today.close, previous.close, indices),
        time: candles.last()?.time + Duration::minutes(5),
        last: today.close,
        previous_close: previous.close,
        open: today.open,
        high: today.high,
        low: today.low,
        volume: today.volume,
        vwap: vwap(&candles[candles.len() - BARS_PER_SESSION as usize..]).last().copied().flatten(),
        year_high: days.iter().map(|d| d.high).max(),
        year_low: days.iter().map(|d| d.low).min(),
    })
}

async fn live_quotes(app: &App) -> Result<Quotes, AppError> {
    let now = (app.clock)();
    if !app.alice.is_connected(now.date()) {
        return Err(AppError::LoginNeeded);
    }
    let tokens: Vec<(&Stock, String)> = STOCKS.iter().filter_map(|s| Some((s, app.feed.token(s.symbol)?))).collect();
    if tokens.is_empty() {
        return Err(AppError::Upstream("Loading Alice Blue's list of shares. This takes a few seconds.".into()));
    }
    let mut wanted: Vec<(Segment, &str)> = tokens.iter().map(|(_, token)| (Segment::Stock, token.as_str())).collect();
    wanted.extend(INDICES.map(|(_, token)| (Segment::Index, token)));
    let mut prices = app.alice.quotes(&wanted, now.date()).await?;
    let indices: Vec<IndexQuote> = INDEX_NAMES
        .iter()
        .zip(INDICES)
        .filter_map(|((index, _), (_, token))| {
            let q = prices.remove(token)?;
            (q.previous_close > 0).then_some(IndexQuote { index, last: q.last, previous_close: q.previous_close })
        })
        .collect();
    // Alice Blue sends the time without a date. Outside market hours it belongs to the last session.
    let day = app.feed.last_candle(NIFTY_INDEX).map_or(now.date(), |at| at.date());
    let quotes = tokens
        .into_iter()
        .filter_map(|(stock, token)| {
            let q = prices.remove(&token)?;
            let time = NaiveTime::parse_from_str(&q.time, "%H:%M").unwrap_or(now.time());
            let year = app.feed.daily(stock.symbol);
            Some(Quote {
                symbol: stock.symbol,
                name: stock.name,
                parts: parts(stock, q.last, q.previous_close, &indices),
                time: day.and_time(time),
                last: q.last,
                previous_close: q.previous_close,
                open: q.open,
                high: q.high,
                low: q.low,
                volume: q.volume,
                vwap: q.average,
                year_high: year.iter().map(|d| d.high.max(q.high)).max(),
                year_low: year.iter().map(|d| d.low.min(q.low)).min(),
            })
        })
        .collect();
    Ok(Quotes { source: Source::Live, weights_from: WEIGHTS_FROM, indices, quotes })
}

pub async fn chart(app: &App, stock: &'static Stock, interval: Interval) -> Result<Chart, AppError> {
    let now = (app.clock)();
    if !app.alice.is_set_up() {
        let all = sample_candles(stock.symbol, now.date());
        let candles = match interval {
            Interval::Day => Candle::daily(&all),
            Interval::FiveMinutes => all[all.len() - CHART_SESSIONS * BARS_PER_SESSION as usize..].to_vec(),
        };
        return Ok(Chart::new(Source::Sample, interval, candles));
    }
    let candles = match interval {
        Interval::Day => app.feed.daily(stock.symbol),
        Interval::FiveMinutes => {
            // Saved candles stay readable when today's login has ended.
            let from = now - Duration::days(9);
            Candle::every(5, &app.with(move |s| s.minutes(stock.symbol, from, now)).await?)
        }
    };
    if candles.is_empty() {
        return Err(if app.alice.is_connected(now.date()) {
            AppError::Upstream("This chart is still loading from Alice Blue. The first download takes about a minute.".into())
        } else {
            AppError::LoginNeeded
        });
    }
    Ok(Chart::new(Source::Live, interval, candles))
}

impl Chart {
    pub fn new(source: Source, interval: Interval, candles: Vec<Candle>) -> Self {
        Self {
            source,
            ema9: ema(&candles, 9),
            ema21: ema(&candles, 21),
            ema50: ema(&candles, 50),
            vwap: (interval == Interval::FiveMinutes).then(|| vwap(&candles)),
            candles,
        }
    }
}

/// A small repeatable generator, so sample charts look the same on every reload.
struct Random(u64);

impl Random {
    fn seeded(text: &str) -> Self {
        let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325, |h: u64, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
        Self(hash | 1)
    }

    /// Evenly spread between -1 and 1.
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }
}

/// Made-up 5-minute candles. Every stock starts at 1,000, so none can be taken for a real price.
pub fn sample_candles(symbol: &str, today: NaiveDate) -> Vec<Candle> {
    let mut days: Vec<NaiveDate> = (1..)
        .map(|back| today - Duration::days(back))
        .filter(|d| !matches!(d.weekday(), Weekday::Sat | Weekday::Sun))
        .take(SESSIONS)
        .collect();
    days.reverse();

    let open = NaiveTime::from_hms_opt(9, 15, 0).expect("valid time");
    let mut random = Random::seeded(symbol);
    let mut price = 1_000_00.0;
    let tick = |p: f64| ((p / 5.0).round() * 5.0) as Paise;
    let mut candles = Vec::with_capacity(SESSIONS * BARS_PER_SESSION as usize);
    for day in days {
        price *= 1.0 + 0.006 * random.next();
        let drift = 0.0002 * random.next();
        for bar in 0..BARS_PER_SESSION {
            let start = price;
            price *= 1.0 + drift + 0.0016 * random.next();
            let wick = price * 0.0008;
            // Busy at the open and close, quiet at midday.
            let edge = (bar as f64 / (BARS_PER_SESSION - 1) as f64 * 2.0 - 1.0).powi(2);
            candles.push(Candle {
                time: day.and_time(open) + Duration::minutes(5 * bar),
                open: tick(start),
                high: tick(start.max(price) + wick * random.next().abs()),
                low: tick(start.min(price) - wick * random.next().abs()),
                close: tick(price),
                volume: (40_000.0 * (0.6 + 1.4 * edge) * (1.2 + random.next())) as i64,
            });
        }
    }
    candles
}
