use chrono::NaiveDateTime;

use crate::{Candle, Side, ema, vwap};

const VOLUME_BARS: usize = 20;
/// VWAP counts as rising or falling against its value this many candles ago.
const VWAP_LOOKBACK: usize = 3;

/// Closed 5-minute index candles with the indicators the entry rules use.
#[derive(Debug, Clone)]
pub struct Study {
    pub candles: Vec<Candle>,
    pub ema9: Vec<Option<f64>>,
    pub ema21: Vec<Option<f64>>,
    pub ema50: Vec<Option<f64>>,
    pub vwap: Vec<Option<f64>>,
    /// Average volume of the last 20 candles, counting the current one, as TradingView does.
    pub average_volume: Vec<Option<f64>>,
}

impl Study {
    /// `complete[i]` says whether candle `i` has the volume of every stock. An average that touches
    /// an incomplete candle is left empty, because it would be wrong without looking wrong.
    pub fn new(candles: Vec<Candle>, complete: &[bool]) -> Self {
        let known = |range: std::ops::Range<usize>| complete.get(range).is_some_and(|c| c.iter().all(|ok| *ok));
        let average_volume = (0..candles.len())
            .map(|i| {
                let from = (i + 1).checked_sub(VOLUME_BARS)?;
                let total: i64 = candles[from..=i].iter().map(|c| c.volume).sum();
                known(from..i + 1).then_some(total as f64 / VOLUME_BARS as f64)
            })
            .collect();
        let mut day_start = 0;
        let vwap = vwap(&candles)
            .into_iter()
            .enumerate()
            .map(|(i, value)| {
                if candles[i].time.date() != candles[day_start].time.date() {
                    day_start = i;
                }
                value.filter(|_| known(day_start..i + 1))
            })
            .collect();
        Self {
            ema9: ema(&candles, 9),
            ema21: ema(&candles, 21),
            ema50: ema(&candles, 50),
            vwap,
            average_volume,
            candles,
        }
    }

    /// Uses another source's VWAP in place of the calculated one.
    pub fn with_vwap(mut self, vwap: Vec<Option<f64>>) -> Self {
        self.vwap = vwap;
        self
    }

    /// Adds the candle still being built, for an early look. Its volume isn't known yet, so VWAP
    /// carries over and the volume rule stays unanswered.
    pub fn preview(&self, forming: Candle) -> Self {
        let mut candles = self.candles.clone();
        candles.push(forming);
        let carried = |line: &[Option<f64>], last| line.iter().copied().chain([last]).collect();
        Self {
            ema9: ema(&candles, 9),
            ema21: ema(&candles, 21),
            ema50: ema(&candles, 50),
            vwap: carried(&self.vwap, self.vwap.last().copied().flatten()),
            average_volume: carried(&self.average_volume, None),
            candles,
        }
    }

    pub fn position(&self, time: NaiveDateTime) -> Option<usize> {
        self.candles.binary_search_by_key(&time, |c| c.time).ok()
    }

    /// Entry rule 2. For CE: EMA 9 > 21 > 50, and price above a rising VWAP. For PE, the reverse.
    /// `None` means there isn't enough data to tell.
    pub fn trend(&self, i: usize, side: Side) -> Option<bool> {
        let (fast, middle, slow, vwap) = (self.ema9[i]?, self.ema21[i]?, self.ema50[i]?, self.vwap[i]?);
        let before = i.checked_sub(VWAP_LOOKBACK)?;
        if self.candles[before].time.date() != self.candles[i].time.date() {
            return None;
        }
        let earlier = self.vwap[before]?;
        let close = self.candles[i].close as f64;
        Some(match side {
            Side::Ce => fast > middle && middle > slow && close > vwap && vwap > earlier,
            Side::Pe => fast < middle && middle < slow && close < vwap && vwap < earlier,
        })
    }

    /// Entry rule 4: volume at or above the 20-candle average.
    pub fn busy(&self, i: usize) -> Option<bool> {
        Some(self.candles[i].volume as f64 >= self.average_volume[i]?)
    }

    /// The answers that have to agree with the trader's own chart.
    pub fn answers(&self, i: usize) -> Option<Answers> {
        Some(Answers { ce_trend: self.trend(i, Side::Ce)?, pe_trend: self.trend(i, Side::Pe)?, busy: self.busy(i)? })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Answers {
    pub ce_trend: bool,
    pub pe_trend: bool,
    pub busy: bool,
}
