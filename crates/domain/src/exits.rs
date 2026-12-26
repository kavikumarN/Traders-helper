//! Decides the next change to a trade's one exit order. It only decides: sending it is the server's job.

use crate::{Paise, TICK, TrailRules};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExitPlan {
    pub entry: Paise,
    pub first_stop: Paise,
    pub target: Option<Paise>,
    pub trailing: bool,
    /// Round-trip charges for each unit.
    pub charges: Paise,
    pub rules: TrailRules,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExitNow {
    /// The stop in force, or the one to go back to while selling at the target.
    pub stop: Paise,
    /// The exit order is a limit order at the target, so no stop is in force.
    pub at_target: bool,
    /// Closes of 5-minute candles since the entry.
    pub best_close: Option<Paise>,
    pub last_close: Option<Paise>,
    pub price: Paise,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Hold,
    RaiseStop(Paise),
    /// Turn the stop into a limit order at this price.
    SellAtTarget(Paise),
    /// The price fell back before the limit order filled, so protect the trade again.
    RestoreStop(Paise),
}

/// The target order has to miss by this share of the first risk before the stop comes back. Without
/// it, a price sitting at the target would change the order every few seconds.
const MISS: f64 = 0.1;

impl TrailRules {
    /// The stop after a candle closes. It never moves down.
    pub fn raised_stop(&self, plan: (Paise, Paise, Paise), stop: Paise, best_close: Paise, close: Paise) -> Paise {
        let (entry, first_stop, charges) = plan;
        let first_risk = (entry - first_stop) as f64;
        let ahead = |multiple: f64| entry + (first_risk * multiple) as Paise;
        let wanted = if best_close >= ahead(self.trail_from) {
            best_close - (first_risk * self.trail_by) as Paise
        } else if best_close >= ahead(self.breakeven_at) {
            entry + charges
        } else {
            return stop;
        };
        // On a valid tick, and always below the current price.
        stop.max(on_tick(wanted.min(close - TICK)))
    }

    pub fn far_target_price(&self, entry: Paise, first_stop: Paise) -> Paise {
        entry + ((entry - first_stop) as f64 * self.far_target) as Paise
    }
}

pub fn on_tick(price: Paise) -> Paise {
    price - price.rem_euclid(TICK)
}

pub fn next_step(plan: &ExitPlan, now: &ExitNow) -> Step {
    let below_price = on_tick(now.price - TICK);
    let stop = match (now.best_close, now.last_close) {
        (Some(best), Some(last)) if plan.trailing => {
            plan.rules.raised_stop((plan.entry, plan.first_stop, plan.charges), now.stop, best, last)
        }
        _ => now.stop,
    };
    if let Some(target) = plan.target.map(on_tick)
        && now.price >= target
    {
        return if now.at_target { Step::Hold } else { Step::SellAtTarget(target) };
    }
    let miss = ((plan.entry - plan.first_stop) as f64 * MISS) as Paise;
    if now.at_target && plan.target.is_some_and(|target| now.price > target - miss) {
        return Step::Hold;
    }
    if now.at_target {
        // A stop has to be below the price. If the price is already lower, this one triggers at once.
        return Step::RestoreStop(stop.min(below_price));
    }
    let raised = stop.min(below_price);
    if raised > now.stop { Step::RaiseStop(raised) } else { Step::Hold }
}
