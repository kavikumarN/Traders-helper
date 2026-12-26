//! Smart Money Concepts marks on closed candles. Traders define these terms differently, so each
//! definition here is written out. A mark is fixed once its last candle closes: later candles can use
//! it up, but never move or remove it.

use chrono::NaiveDateTime;
use serde::Serialize;

use crate::{Candle, Paise};

/// A swing has this many lower highs (or higher lows) on each side.
const WING: usize = 2;
/// Two swings this close count as equal.
const EQUAL: Paise = 5_00;
/// Smaller fair value gaps are noise on Nifty.
const SMALLEST_GAP: Paise = 3_00;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Up,
    Down,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Swing,
    Equal,
    PreviousDay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum What {
    /// Two swing highs (direction up) or lows (down) at about the same price.
    EqualLevels,
    /// Price went through a level and closed back inside. Direction is where it may turn to, so
    /// a sweep of a low points up.
    Sweep { level: Level },
    /// A close beyond the last swing, with the trend.
    BreakOfStructure,
    /// A close beyond the last swing, against the trend.
    ChangeOfCharacter,
    /// The last opposite candle before the move that broke structure.
    OrderBlock,
    /// Three candles where the first and third don't overlap.
    FairValueGap,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Mark {
    #[serde(flatten)]
    pub what: What,
    pub direction: Direction,
    /// The candle where the level or zone began.
    pub from: NaiveDateTime,
    /// The candle whose close confirmed it.
    pub confirmed: NaiveDateTime,
    pub low: Paise,
    pub high: Paise,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Structure {
    /// In the order they were confirmed.
    pub marks: Vec<Mark>,
    pub trend: Option<Direction>,
    /// The newest confirmed swings.
    pub swing_high: Option<Paise>,
    pub swing_low: Option<Paise>,
}

#[derive(Debug, Clone, Copy)]
struct Line {
    level: Level,
    price: Paise,
    at: usize,
}

/// Highs and lows are handled by the same code: `flip` is 1 for highs and -1 for lows, so "beyond"
/// is always "greater".
struct Watch {
    flip: Paise,
    /// Levels that price hasn't gone through yet.
    lines: Vec<Line>,
    /// The swing whose break changes structure.
    swing: Option<Line>,
    newest: Option<Paise>,
}

impl Watch {
    fn new(flip: Paise) -> Self {
        Self { flip, lines: vec![], swing: None, newest: None }
    }

    /// The furthest price of a candle on this side.
    fn tip(&self, c: &Candle) -> Paise {
        if self.flip == 1 { c.high } else { c.low }
    }

    /// The way price goes when it breaks out on this side.
    fn outward(&self) -> Direction {
        if self.flip == 1 { Direction::Up } else { Direction::Down }
    }

    fn inward(&self) -> Direction {
        if self.flip == 1 { Direction::Down } else { Direction::Up }
    }

    fn is_swing(&self, candles: &[Candle], at: usize) -> bool {
        let tip = |k: usize| self.tip(&candles[k]) * self.flip;
        (at - WING..at).all(|k| tip(k) < tip(at)) && (at + 1..=at + WING).all(|k| tip(k) <= tip(at))
    }
}

/// Marks everything on closed candles, oldest first.
pub fn structure(candles: &[Candle]) -> Structure {
    let mut out = Structure::default();
    let mut watches = [Watch::new(1), Watch::new(-1)];
    let mut day_start = 0;
    for (i, candle) in candles.iter().enumerate() {
        let new_day = i > 0 && candles[i - 1].time.date() != candle.time.date();
        for watch in &mut watches {
            if new_day {
                let yesterday = &candles[day_start..i];
                let price = yesterday.iter().map(|c| watch.tip(c) * watch.flip).max().unwrap_or_default() * watch.flip;
                watch.lines.retain(|l| l.level != Level::PreviousDay);
                watch.lines.push(Line { level: Level::PreviousDay, price, at: day_start });
            }
            sweeps(watch, candle, candles, &mut out);
            breaks(watch, candles, i, &mut out);
            if i >= 2 * WING && watch.is_swing(candles, i - WING) {
                add_swing(watch, candles, i, &mut out);
            }
        }
        if new_day {
            day_start = i;
        }
        gap(candles, i, &mut out);
    }
    out.swing_high = watches[0].newest;
    out.swing_low = watches[1].newest;
    out
}

fn sweeps(watch: &mut Watch, candle: &Candle, candles: &[Candle], out: &mut Structure) {
    let flip = watch.flip;
    let through = |l: &Line| watch.tip(candle) * flip > l.price * flip;
    let taken: Vec<Line> = watch.lines.iter().copied().filter(through).collect();
    watch.lines.retain(|l| candle_tip(flip, candle) * flip <= l.price * flip);
    // One wick can pass several levels. The most watched one names the sweep.
    let back_inside = |l: &&Line| candle.close * flip < l.price * flip;
    if let Some(line) = taken.iter().filter(back_inside).max_by_key(|l| (l.level, l.price * flip)) {
        out.marks.push(Mark {
            what: What::Sweep { level: line.level },
            direction: watch.inward(),
            from: candles[line.at].time,
            confirmed: candle.time,
            low: line.price,
            high: line.price,
        });
    }
}

fn candle_tip(flip: Paise, c: &Candle) -> Paise {
    if flip == 1 { c.high } else { c.low }
}

fn breaks(watch: &mut Watch, candles: &[Candle], i: usize, out: &mut Structure) {
    let candle = &candles[i];
    let Some(swing) = watch.swing.filter(|s| candle.close * watch.flip > s.price * watch.flip) else { return };
    watch.swing = None;
    let direction = watch.outward();
    let with_trend = out.trend.is_none_or(|t| t == direction);
    out.trend = Some(direction);
    let mut add = |what, from: usize, low, high| {
        out.marks.push(Mark { what, direction, from: candles[from].time, confirmed: candle.time, low, high });
    };
    let what = if with_trend { What::BreakOfStructure } else { What::ChangeOfCharacter };
    add(what, swing.at, swing.price, swing.price);

    // The move began at the furthest point back since the swing. Its order block is the last candle
    // there that closed the other way.
    let other_tip = |k: &usize| candle_tip(-watch.flip, &candles[*k]) * watch.flip;
    let start = (swing.at..=i).min_by_key(|k| (other_tip(k), std::cmp::Reverse(*k))).unwrap_or(i);
    let opposite = |k: &usize| (candles[*k].close - candles[*k].open) * watch.flip < 0;
    if let Some(block) = (swing.at..=start).rev().find(opposite) {
        add(What::OrderBlock, block, candles[block].low, candles[block].high);
    }
}

fn add_swing(watch: &mut Watch, candles: &[Candle], i: usize, out: &mut Structure) {
    let at = i - WING;
    let price = watch.tip(&candles[at]);
    watch.newest = Some(price);
    watch.swing = Some(Line { level: Level::Swing, price, at });
    // A level that price already swept isn't in the list, so it can't become an equal level.
    let twin = watch.lines.iter().position(|l| l.level != Level::PreviousDay && (l.price - price).abs() <= EQUAL);
    let level = if let Some(twin) = twin {
        let first = watch.lines.remove(twin);
        out.marks.push(Mark {
            what: What::EqualLevels,
            direction: watch.outward(),
            from: candles[first.at].time,
            confirmed: candles[i].time,
            low: first.price.min(price),
            high: first.price.max(price),
        });
        Level::Equal
    } else {
        Level::Swing
    };
    watch.lines.push(Line { level, price, at });
}

fn gap(candles: &[Candle], i: usize, out: &mut Structure) {
    let Some(first) = i.checked_sub(2).map(|k| &candles[k]) else { return };
    let third = &candles[i];
    // The jump between two days isn't a gap in trading.
    if first.time.date() != third.time.date() {
        return;
    }
    let mut add = |direction, low: Paise, high: Paise| {
        if high - low >= SMALLEST_GAP {
            let (from, confirmed) = (candles[i - 1].time, third.time);
            out.marks.push(Mark { what: What::FairValueGap, direction, from, confirmed, low, high });
        }
    };
    add(Direction::Up, first.high, third.low);
    add(Direction::Down, third.high, first.low);
}

/// True while no later candle has traded through the whole zone.
pub fn is_unused(mark: &Mark, candles: &[Candle]) -> bool {
    candles.iter().filter(|c| c.time > mark.confirmed).all(|c| match mark.direction {
        Direction::Up => c.low > mark.low,
        Direction::Down => c.high < mark.high,
    })
}
