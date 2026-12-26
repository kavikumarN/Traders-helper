use chrono::{Duration, NaiveDateTime, Timelike};
use serde::Serialize;

use crate::Paise;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Candle {
    pub time: NaiveDateTime,
    pub open: Paise,
    pub high: Paise,
    pub low: Paise,
    pub close: Paise,
    pub volume: i64,
}

impl Candle {
    /// Joins consecutive candles into one that starts at the first one's time.
    pub fn merge(parts: &[Self]) -> Option<Self> {
        let (first, last) = (parts.first()?, parts.last()?);
        Some(Self {
            time: first.time,
            open: first.open,
            high: parts.iter().map(|c| c.high).max()?,
            low: parts.iter().map(|c| c.low).min()?,
            close: last.close,
            volume: parts.iter().map(|c| c.volume).sum(),
        })
    }

    /// The start of the candle that `time` falls in.
    pub fn bucket(minutes: u32, time: NaiveDateTime) -> NaiveDateTime {
        let past = time.hour() * 60 + time.minute();
        time - Duration::minutes((past % minutes).into()) - Duration::seconds(time.second().into())
    }

    /// Groups candles into ones that start on every `minutes` mark, such as 9:15 and 9:20.
    pub fn every(minutes: u32, candles: &[Self]) -> Vec<Self> {
        let start = |c: &Self| Self::bucket(minutes, c.time);
        candles
            .chunk_by(|a, b| start(a) == start(b))
            .filter_map(|part| Some(Self { time: start(part.first()?), ..Self::merge(part)? }))
            .collect()
    }

    pub fn daily(candles: &[Self]) -> Vec<Self> {
        candles.chunk_by(|a, b| a.time.date() == b.time.date()).filter_map(Self::merge).collect()
    }
}

/// Exponential moving average of closes, in paise. It starts from a simple average, so the first
/// `period - 1` values are empty.
pub fn ema(candles: &[Candle], period: usize) -> Vec<Option<f64>> {
    let weight = 2.0 / (period as f64 + 1.0);
    let mut sum = 0.0;
    let mut average = None;
    candles
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let close = c.close as f64;
            average = match average {
                Some(previous) => Some(previous + weight * (close - previous)),
                None => {
                    sum += close;
                    (i + 1 == period).then(|| sum / period as f64)
                }
            };
            average
        })
        .collect()
}

/// Volume-weighted average of each candle's typical price, in paise, restarting every day.
pub fn vwap(candles: &[Candle]) -> Vec<Option<f64>> {
    let (mut day, mut value, mut volume) = (None, 0.0, 0.0);
    candles
        .iter()
        .map(|c| {
            if day != Some(c.time.date()) {
                (day, value, volume) = (Some(c.time.date()), 0.0, 0.0);
            }
            value += (c.high + c.low + c.close) as f64 / 3.0 * c.volume as f64;
            volume += c.volume as f64;
            (volume > 0.0).then(|| value / volume)
        })
        .collect()
}
