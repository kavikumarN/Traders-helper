//! Compares selling at +1%, a fixed target, a stop that follows a winning trade, and that
//! stop with a far target. Works on the option's own
//! premium, bought first and sold later. Nothing here can place or change an order.

use serde::{Deserialize, Serialize};

use crate::{FieldError, Paise};

/// NSE options trade in steps of 5 paise.
const TICK: Paise = 5;

/// One closed 5-minute candle after entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Bar {
    pub high: Paise,
    pub low: Paise,
    pub close: Paise,
}

/// Distances are multiples of the first stop distance.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TrailRules {
    /// A close this far ahead moves the stop to entry plus charges.
    pub breakeven_at: f64,
    /// A close this far ahead starts the trail.
    pub trail_from: f64,
    /// The trail sits this far below the best close.
    pub trail_by: f64,
    /// The far target used together with the trail, to catch a spike the trail would give back.
    pub far_target: f64,
    /// Leave if none of this many first candles closes in profit.
    pub idle_candles: usize,
}

impl Default for TrailRules {
    fn default() -> Self {
        Self { breakeven_at: 1.0, trail_from: 2.0, trail_by: 1.0, far_target: 4.0, idle_candles: 4 }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct TrailInput {
    pub entry: Paise,
    pub stop: Paise,
    pub target: Paise,
    pub bars: Vec<Bar>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ending {
    Stop,
    RaisedStop,
    Target,
    Idle,
    /// The candles ran out, so this is the last close, not a real exit.
    StillOpen,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Path {
    /// The stop in force during each candle, up to the exit.
    pub stops: Vec<Paise>,
    pub exit: Paise,
    pub ending: Ending,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Comparison {
    pub rules: TrailRules,
    /// How far the trail sits below the best close.
    pub trail_distance: Paise,
    /// The average high-to-low move of one candle. A trail tighter than this gets hit by normal swings.
    pub average_swing: Paise,
    /// Sells at a gain of 1% of the premium.
    pub quick: Path,
    pub fixed: Path,
    pub trailing: Path,
    /// The trailing stop and the far target together.
    pub both: Path,
}

pub fn validate_trail(input: &TrailInput) -> Vec<FieldError> {
    let mut errors = Vec::new();
    let mut check = |ok: bool, field: &'static str, message: &'static str| {
        if !ok {
            errors.push(FieldError { field, message });
        }
    };
    let price = |p: Paise| (1..=10_00_000_00).contains(&p);
    check(price(input.entry), "entry", "Enter the premium you paid.");
    check(price(input.stop) && input.stop < input.entry, "stop", "The stop must be below the entry.");
    check(price(input.target) && input.target > input.entry, "target", "The target must be above the entry.");
    check((1..=75).contains(&input.bars.len()), "bars", "Enter between 1 and 75 candles.");
    check(
        input.bars.iter().all(|b| price(b.low) && price(b.high) && b.low <= b.close && b.close <= b.high),
        "bars",
        "In every candle, the close must be between the low and the high.",
    );
    errors
}

/// `charges` is the round-trip cost per unit, so that a breakeven stop really breaks even.
pub fn compare(input: &TrailInput, charges: Paise, rules: TrailRules) -> Comparison {
    let quick_target = input.entry + (input.entry / 100).max(TICK);
    let far_target = input.entry + ((input.entry - input.stop) as f64 * rules.far_target) as Paise;
    let swings: Paise = input.bars.iter().map(|b| b.high - b.low).sum();
    Comparison {
        rules,
        trail_distance: ((input.entry - input.stop) as f64 * rules.trail_by) as Paise,
        average_swing: swings / input.bars.len().max(1) as Paise,
        quick: run(input, charges, rules, Some(quick_target), false),
        fixed: run(input, charges, rules, Some(input.target), false),
        trailing: run(input, charges, rules, None, true),
        both: run(input, charges, rules, Some(far_target), true),
    }
}

fn run(input: &TrailInput, charges: Paise, rules: TrailRules, target: Option<Paise>, trailing: bool) -> Path {
    let first_risk = (input.entry - input.stop) as f64;
    let ahead = |multiple: f64| input.entry + (first_risk * multiple) as Paise;
    let mut stop = input.stop;
    let mut best_close = Paise::MIN;
    let mut stops = Vec::new();

    for (i, bar) in input.bars.iter().enumerate() {
        stops.push(stop);
        // A candle doesn't say whether its high or low came first, so assume the worse order.
        if bar.low <= stop {
            // The whole candle below the stop means the price jumped past it.
            let exit = if bar.high < stop { bar.low } else { stop };
            let ending = if stop > input.stop { Ending::RaisedStop } else { Ending::Stop };
            return Path { stops, exit, ending };
        }
        if let Some(target) = target.filter(|t| bar.high >= *t) {
            return Path { stops, exit: target, ending: Ending::Target };
        }
        best_close = best_close.max(bar.close);
        if i + 1 == rules.idle_candles && best_close <= input.entry {
            return Path { stops, exit: bar.close, ending: Ending::Idle };
        }
        if trailing {
            let wanted = if best_close >= ahead(rules.trail_from) {
                best_close - (first_risk * rules.trail_by) as Paise
            } else if best_close >= ahead(rules.breakeven_at) {
                input.entry + charges
            } else {
                stop
            };
            // Only ever up, on a valid tick, and always below the current price.
            let wanted = wanted.min(bar.close - TICK);
            stop = stop.max(wanted - wanted.rem_euclid(TICK));
        }
    }
    let exit = input.bars.last().map_or(input.entry, |b| b.close);
    Path { stops, exit, ending: Ending::StillOpen }
}
