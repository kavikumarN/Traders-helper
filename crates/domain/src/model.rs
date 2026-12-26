use chrono::{NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};

use crate::TICK;

pub type Paise = i64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Live,
    Paper,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Setup {
    /// Trend pullback: the five live entry rules.
    Pullback,
    /// Setup B, opening-range break and retest. Paper only during the trial.
    OpeningRange,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Side {
    Ce,
    Pe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Moneyness {
    Atm,
    Itm1,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExitReason {
    Stop,
    IndexClose,
    FourCandles,
    Target,
    TimeExit,
    Manual,
}

/// What the trader records. `None` means "not recorded", which is different from "no".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TradeInput {
    pub mode: Mode,
    pub setup: Setup,
    pub side: Side,
    pub strike: i64,
    pub expiry: NaiveDate,
    pub moneyness: Moneyness,
    pub lots: i64,
    pub lot_size: i64,
    pub entry_at: NaiveDateTime,
    pub entry_premium: Paise,
    pub stop_premium: Option<Paise>,
    pub target_premium: Option<Paise>,
    pub index_entry: Option<Paise>,
    pub index_stop: Option<Paise>,
    pub index_target: Option<Paise>,
    /// Answers to the five entry rules, in order.
    pub rules: [Option<bool>; 5],
    pub reason: String,
    pub exit_at: Option<NaiveDateTime>,
    pub exit_premium: Option<Paise>,
    pub exit_reason: Option<ExitReason>,
    pub charges: Option<Paise>,
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trade {
    pub id: String,
    pub version: i64,
    /// The risk limit in force at entry. Stored, so later settings changes don't rewrite history.
    pub one_r: Paise,
    pub void_reason: Option<String>,
    pub has_screenshot: bool,
    #[serde(flatten)]
    pub input: TradeInput,
}

impl TradeInput {
    pub fn quantity(&self) -> i64 {
        self.lots * self.lot_size
    }
}

impl Trade {
    pub fn is_live(&self) -> bool {
        self.input.mode == Mode::Live && self.void_reason.is_none()
    }

    pub fn is_open(&self) -> bool {
        self.input.exit_at.is_none()
    }

    /// Profit or loss before charges, or `None` while open.
    pub fn gross(&self) -> Option<Paise> {
        Some((self.input.exit_premium? - self.input.entry_premium) * self.input.quantity())
    }

    /// Profit or loss after charges, or `None` while open.
    /// Uses an estimate until the real charges are entered.
    pub fn net(&self, settings: &Settings) -> Option<Paise> {
        let (entry, exit, quantity) = (self.input.entry_premium, self.input.exit_premium?, self.input.quantity());
        Some(self.gross()? - self.input.charges.unwrap_or_else(|| settings.charges(quantity, entry, exit)))
    }

    pub fn result_r(&self, settings: &Settings) -> Option<f64> {
        Some(self.net(settings)? as f64 / self.one_r as f64)
    }
}

/// Money added to (positive) or taken out of (negative) the trading account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CashFlow {
    pub id: String,
    pub date: NaiveDate,
    pub amount: Paise,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub start_capital: Paise,
    pub trial_start: NaiveDate,
    pub trial_trades: i64,
    pub lot_size: i64,
    pub max_lots: i64,
    pub max_risk: Paise,
    /// Whether the risk limit has to cover charges as well as the premium loss.
    pub risk_includes_charges: bool,
    /// The least that a round trip is assumed to cost. Dearer or larger trades cost more: see `charges`.
    pub charges_allowance: Paise,
    pub max_buys_per_day: i64,
    pub day_profit_limit: Paise,
    pub day_loss_limit: Paise,
    pub week_loss_limit_r: f64,
    pub drawdown_reduce_pct: f64,
    pub drawdown_paper_pct: f64,
    pub reduced_risk_pct: f64,
    pub max_index_stop: Paise,
    pub min_reward_ratio: f64,
    pub delta_atm: f64,
    pub delta_itm1: f64,
    /// If true, current-week options may be bought on Tuesday before 11:00.
    pub tuesday_current_week: bool,
}

/// Charges for buying and then selling NIFTY options at Alice Blue: Rs 20 for each order, exchange and
/// SEBI fees with GST, stamp duty on the buy, and securities transaction tax on the sale at the rate
/// in force since 1 April 2026.
pub fn estimated_charges(quantity: i64, buy: Paise, sell: Paise) -> Paise {
    let (bought, sold) = ((buy * quantity) as f64, (sell * quantity) as f64);
    let taxed = 40_00.0 + (0.000_350_3 + 0.000_001) * (bought + sold);
    (taxed * 1.18 + 0.000_03 * bought + 0.0015 * sold).ceil() as Paise
}

impl Settings {
    pub fn charges(&self, quantity: i64, buy: Paise, sell: Paise) -> Paise {
        estimated_charges(quantity, buy, sell).max(self.charges_allowance)
    }

    /// How far above the entry a sale has to be to cover all charges, rounded up to a 5-paise tick.
    pub fn breakeven_charges(&self, quantity: i64, entry: Paise) -> Paise {
        let each = (self.charges(quantity, entry, entry) + quantity - 1) / quantity;
        (each + TICK - 1) / TICK * TICK
    }
}

/// Starting values for a new data file. The capital and trial start are placeholders:
/// the app asks the trader to set their own.
impl Default for Settings {
    fn default() -> Self {
        Self {
            start_capital: 1_00_000_00,
            trial_start: NaiveDate::from_ymd_opt(2026, 1, 1).expect("valid date"),
            trial_trades: 20,
            lot_size: 65,
            max_lots: 1,
            max_risk: 1_000_00,
            risk_includes_charges: true,
            charges_allowance: 90_00,
            max_buys_per_day: 2,
            day_profit_limit: 2_000_00,
            day_loss_limit: 2_000_00,
            week_loss_limit_r: 4.0,
            drawdown_reduce_pct: 10.0,
            drawdown_paper_pct: 20.0,
            reduced_risk_pct: 1.5,
            max_index_stop: 30_00,
            min_reward_ratio: 2.0,
            delta_atm: 0.5,
            delta_itm1: 0.6,
            tuesday_current_week: false,
        }
    }
}
