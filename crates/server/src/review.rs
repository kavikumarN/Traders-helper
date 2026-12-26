//! What the logged trades show, and what the trader decided about each rule.

use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::{Duration, NaiveDateTime};
use domain::{Candle, Direction, Report, Side, Trade, What, report, structure};
use serde::{Deserialize, Serialize};

use crate::{App, Book, Store, error::AppError, feed::NIFTY_INDEX};

/// A sweep counts for an entry within this many minutes of its close.
const SWEEP_LASTS: i64 = 30;
/// The rules that can be decided on. The web app holds their wording.
const RULES: [&str; 9] = [
    "window", "trend", "pullback", "volume", "stop_and_target", "strike_and_expiry", "exits", "daily_limits", "setup_b",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Keep,
    Change,
    Stop,
}

#[derive(Debug, Clone, Serialize)]
pub struct Decision {
    pub rule: String,
    pub decision: Verdict,
    pub note: String,
    pub at: NaiveDateTime,
}

#[derive(Serialize)]
pub struct View {
    #[serde(flatten)]
    report: Report,
    decisions: Vec<Decision>,
}

pub async fn view(State(app): State<App>) -> Result<Json<View>, AppError> {
    let now = (app.clock)();
    app.with(move |store| {
        let book = Book::load(store)?;
        let sweeps = sweeps(store, &book.trades, now)?;
        Ok(Json(View {
            report: report(&book.settings, &book.trades, &book.flows, &sweeps),
            decisions: store.decisions()?,
        }))
    })
    .await
}

/// Whether a liquidity sweep supported each entry. It reads only candles that had closed by then.
/// Trades without saved candles just before the entry are left out.
fn sweeps(store: &mut Store, trades: &[Trade], now: NaiveDateTime) -> Result<HashMap<String, bool>, AppError> {
    let Some(first) = trades.iter().map(|t| t.input.entry_at).min() else { return Ok(HashMap::new()) };
    // A few earlier days, so that older levels are known at the first trade.
    let candles = Candle::every(5, &store.minutes(NIFTY_INDEX, first - Duration::days(10), now)?);
    let marks = structure(&candles).marks;
    let closes = |time: NaiveDateTime| time + Duration::minutes(5);
    let supported = |t: &Trade| {
        let entry = t.input.entry_at;
        let last = candles[..candles.partition_point(|c| closes(c.time) <= entry)].last()?;
        if entry - closes(last.time) > Duration::minutes(5) {
            return None;
        }
        let wanted = if t.input.side == Side::Ce { Direction::Up } else { Direction::Down };
        let recent = |at: NaiveDateTime| at <= entry && entry - at <= Duration::minutes(SWEEP_LASTS);
        let found = marks.iter().any(|m| {
            matches!(m.what, What::Sweep { .. }) && m.direction == wanted && recent(closes(m.confirmed))
        });
        Some((t.id.clone(), found))
    };
    Ok(trades.iter().filter_map(supported).collect())
}

#[derive(Deserialize)]
pub struct NewDecision {
    decision: Verdict,
    note: String,
}

pub async fn decide(
    State(app): State<App>,
    Path(rule): Path<String>,
    Json(new): Json<NewDecision>,
) -> Result<StatusCode, AppError> {
    if !RULES.contains(&rule.as_str()) {
        return Err(AppError::NotFound);
    }
    let note = new.note.trim().to_owned();
    if note.len() > 500 {
        return Err(AppError::BadRequest("Keep the note under 500 characters."));
    }
    let decision = Decision { rule, decision: new.decision, note, at: (app.clock)() };
    app.with(move |store| store.save_decision(&decision)).await?;
    Ok(StatusCode::NO_CONTENT)
}
