//! Smart Money Concepts on Nifty spot. Background only: it never changes the BUY or WAIT decision.

use axum::{
    Json,
    extract::{Query, State},
};
use chrono::{Duration, NaiveDateTime};
use domain::{Candle, Direction, Mark, Paise, What, is_unused, structure};
use serde::{Deserialize, Serialize};

use crate::{
    App,
    error::AppError,
    market::{Chart, Interval},
    nifty::{self, Nifty},
};

const SHOWN_DAYS: i64 = 4;

#[derive(Deserialize)]
pub struct Wanted {
    minutes: u32,
}

#[derive(Serialize)]
struct Shown {
    #[serde(flatten)]
    mark: Mark,
    /// For zones: whether price has yet to trade through it.
    unused: bool,
}

#[derive(Serialize)]
pub struct View {
    #[serde(flatten)]
    chart: Chart,
    trend: Option<Direction>,
    swing_high: Option<Paise>,
    swing_low: Option<Paise>,
    last: Option<Paise>,
    /// Newest first.
    marks: Vec<Shown>,
    /// What the candle still being built would add if it closed now. These can vanish.
    forming: Vec<Mark>,
}

/// Joins 5-minute candles, and keeps apart a last one that isn't finished.
fn joined(minutes: u32, candles: Vec<Candle>, forming: Option<Candle>) -> (Vec<Candle>, Option<Candle>) {
    if minutes == 5 {
        return (candles, forming);
    }
    let end = |c: &Candle| c.time + Duration::minutes(5);
    let last_closed = candles.last().map(end);
    let mut all = candles;
    all.extend(forming);
    let mut joined = Candle::every(minutes, &all);
    let open = |c: &Candle| last_closed.is_none_or(|at: NaiveDateTime| at < c.time + Duration::minutes(minutes.into()));
    let forming = joined.pop_if(|c| open(c));
    (joined, forming)
}

pub async fn view(State(app): State<App>, Query(wanted): Query<Wanted>) -> Result<Json<View>, AppError> {
    if !matches!(wanted.minutes, 5 | 15) {
        return Err(AppError::BadRequest("Choose 5 or 15 minutes."));
    }
    let Nifty { source, study, forming } = nifty::load(&app, (app.clock)()).await?;
    let (candles, forming) = joined(wanted.minutes, study.candles, forming);
    let found = structure(&candles);
    let last = forming.as_ref().or(candles.last()).map(|c| c.close);
    let forming = forming.map_or(vec![], |bar| {
        let mut ahead = candles.clone();
        ahead.push(bar);
        // Everything before it is the same with or without this candle.
        structure(&ahead).marks.split_off(found.marks.len())
    });
    let since = candles.last().map(|c| c.time - Duration::days(SHOWN_DAYS));
    let marks = found
        .marks
        .into_iter()
        .rev()
        .take_while(|m| since.is_some_and(|since| m.confirmed >= since))
        .map(|mark| Shown {
            unused: matches!(mark.what, What::OrderBlock | What::FairValueGap) && is_unused(&mark, &candles),
            mark,
        })
        .collect();
    let mut chart = Chart::new(source, Interval::FiveMinutes, candles);
    // VWAP belongs to the Nifty screen, which knows which volumes are complete.
    chart.vwap = None;
    Ok(Json(View {
        chart,
        trend: found.trend,
        swing_high: found.swing_high,
        swing_low: found.swing_low,
        last,
        marks,
        forming,
    }))
}
