use chrono::{Duration, NaiveDateTime};
use serde::Serialize;

use crate::{Settings, Side, TradeInput};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldError {
    pub field: &'static str,
    pub message: &'static str,
}

const MAX_TEXT: usize = 2_000;
/// Rs 10 lakh, far above any index level or premium. Keeps the arithmetic well inside i64.
const MAX_PRICE: i64 = 10_00_000_00;

/// Rejects entries that cannot be true. Entries that merely break a trading rule are accepted.
pub fn validate_trade(t: &TradeInput, now: NaiveDateTime) -> Vec<FieldError> {
    let mut errors = Vec::new();
    let mut check = |ok: bool, field: &'static str, message: &'static str| {
        if !ok {
            errors.push(FieldError { field, message });
        }
    };
    let price_ok = |p: Option<i64>| p.is_none_or(|p| p > 0 && p <= MAX_PRICE);
    let latest = now + Duration::minutes(5);

    check((1..=200_000).contains(&t.strike), "strike", "Enter the strike, for example 26000.");
    check(t.expiry >= t.entry_at.date(), "expiry", "Expiry can't be before the entry date.");
    check((1..=100).contains(&t.lots), "lots", "Lots must be between 1 and 100.");
    check((1..=10_000).contains(&t.lot_size), "lot_size", "Lot size must be between 1 and 10,000.");
    check(t.entry_at <= latest, "entry_at", "Entry time is in the future.");
    check(price_ok(Some(t.entry_premium)), "entry_premium", "Enter the premium you paid.");
    check(
        price_ok(t.stop_premium) && t.stop_premium.is_none_or(|s| s < t.entry_premium),
        "stop_premium",
        "The premium stop must be below the entry premium.",
    );
    check(
        price_ok(t.target_premium) && t.target_premium.is_none_or(|s| s > t.entry_premium),
        "target_premium",
        "The premium target must be above the entry premium.",
    );
    check(price_ok(t.index_entry), "index_entry", "Enter a valid index level.");
    check(price_ok(t.index_stop), "index_stop", "Enter a valid index level.");
    check(price_ok(t.index_target), "index_target", "Enter a valid index level.");
    if let Some(entry) = t.index_entry {
        let below = |level: Option<i64>| level.is_none_or(|l| l < entry);
        let above = |level: Option<i64>| level.is_none_or(|l| l > entry);
        match t.side {
            Side::Ce => {
                check(below(t.index_stop), "index_stop", "For a CE, the index stop is below the entry.");
                check(above(t.index_target), "index_target", "For a CE, the index target is above the entry.");
            }
            Side::Pe => {
                check(above(t.index_stop), "index_stop", "For a PE, the index stop is above the entry.");
                check(below(t.index_target), "index_target", "For a PE, the index target is below the entry.");
            }
        }
    } else {
        check(
            t.index_stop.is_none() && t.index_target.is_none(),
            "index_entry",
            "Enter the index level at entry as well.",
        );
    }
    check(
        t.exit_at.is_some() == t.exit_premium.is_some(),
        "exit_premium",
        "Enter both the exit time and the exit premium, or neither.",
    );
    check(
        t.exit_at.is_some() || t.exit_reason.is_none(),
        "exit_reason",
        "An open trade can't have an exit reason.",
    );
    check(
        t.exit_at.is_none_or(|x| x >= t.entry_at && x <= latest),
        "exit_at",
        "Exit time must be after the entry and not in the future.",
    );
    // A worthless option can be sold at, or expire at, zero.
    check(
        t.exit_premium.is_none_or(|p| (0..=MAX_PRICE).contains(&p)),
        "exit_premium",
        "Enter a valid exit premium.",
    );
    check(
        t.charges.is_none_or(|c| (0..=MAX_PRICE).contains(&c)),
        "charges",
        "Charges can't be negative.",
    );
    check(t.reason.len() <= MAX_TEXT, "reason", "Keep this under 2,000 characters.");
    check(t.notes.len() <= MAX_TEXT, "notes", "Keep this under 2,000 characters.");
    errors
}

pub fn validate_settings(s: &Settings) -> Vec<FieldError> {
    let mut errors = Vec::new();
    let mut check = |ok: bool, field: &'static str, message: &'static str| {
        if !ok {
            errors.push(FieldError { field, message });
        }
    };
    let money = |p: i64| p > 0 && p <= 100_00_00_000_00;
    let percent = |p: f64| p > 0.0 && p < 100.0;
    check(money(s.start_capital), "start_capital", "Enter an amount above zero.");
    check((1..=1_000).contains(&s.trial_trades), "trial_trades", "Must be between 1 and 1,000.");
    check((1..=10_000).contains(&s.lot_size), "lot_size", "Must be between 1 and 10,000.");
    check((1..=100).contains(&s.max_lots), "max_lots", "Must be between 1 and 100.");
    check(money(s.max_risk), "max_risk", "Enter an amount above zero.");
    check(
        s.charges_allowance >= 0 && (!s.risk_includes_charges || s.charges_allowance < s.max_risk),
        "charges_allowance",
        "Must be zero or more, and below the risk limit.",
    );
    check((1..=50).contains(&s.max_buys_per_day), "max_buys_per_day", "Must be between 1 and 50.");
    check(money(s.day_profit_limit), "day_profit_limit", "Enter an amount above zero.");
    check(money(s.day_loss_limit), "day_loss_limit", "Enter an amount above zero.");
    check(s.week_loss_limit_r > 0.0 && s.week_loss_limit_r <= 100.0, "week_loss_limit_r", "Must be above zero.");
    check(percent(s.drawdown_reduce_pct), "drawdown_reduce_pct", "Must be between 0 and 100.");
    check(
        percent(s.drawdown_paper_pct) && s.drawdown_paper_pct > s.drawdown_reduce_pct,
        "drawdown_paper_pct",
        "Must be larger than the first drawdown level.",
    );
    check(percent(s.reduced_risk_pct), "reduced_risk_pct", "Must be between 0 and 100.");
    check((1_00..=1_000_00).contains(&s.max_index_stop), "max_index_stop", "Must be between 1 and 1,000 points.");
    check(s.min_reward_ratio > 0.0 && s.min_reward_ratio <= 20.0, "min_reward_ratio", "Must be above zero.");
    check(s.delta_atm > 0.0 && s.delta_atm <= 1.0, "delta_atm", "Must be between 0 and 1.");
    check(s.delta_itm1 > 0.0 && s.delta_itm1 <= 1.0, "delta_itm1", "Must be between 0 and 1.");
    errors
}
