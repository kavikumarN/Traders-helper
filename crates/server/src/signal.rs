//! What the rule checker shows: BUY CE, BUY PE or WAIT, and why.

use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::{Duration, NaiveDate, NaiveDateTime};
use domain::{
    Block, Candle, ExitReason, FieldError, Levels, Paise, Side, SideCheck, Signal, account_at, check_side, day_status,
    due_exits, live_signal, near_event,
};
use serde::{Deserialize, Serialize};

use crate::{
    App, Book,
    error::AppError,
    feed::market_open,
    market::Source,
    nifty::{self, Match, Nifty},
    valid, valid_id,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub at: NaiveDateTime,
    pub name: String,
}

/// Why the decision is WAIT. Everything that applies is listed, most basic first.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Reason {
    Sample,
    ChartNotMatched,
    DataStale,
    MarketClosed,
    Blocked { block: Block },
    Event { name: String, at: NaiveDateTime },
    NoExpiry,
    /// The lot size in Settings differs from Alice Blue's, so every risk figure would be wrong.
    LotSize { settings: i64, broker: i64 },
    /// Settings still hold the placeholder capital.
    SettingsNeeded,
    NoSetup,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Decision {
    BuyCe,
    BuyPe,
    Wait,
}

#[derive(Serialize)]
pub struct View {
    source: Source,
    decision: Decision,
    reasons: Vec<Reason>,
    signal: Option<Signal>,
    /// The last closed candle, which the side checks describe.
    candle: Option<Candle>,
    sides: Vec<SideCheck>,
    /// Sides whose trend and pullback would pass if the forming candle closed now.
    early: Vec<Side>,
    levels: Levels,
    events: Vec<Event>,
    exits: HashMap<String, Vec<ExitReason>>,
    #[serde(rename = "match")]
    matched: Match,
}

pub async fn view(State(app): State<App>) -> Result<Json<View>, AppError> {
    let now = (app.clock)();
    let Nifty { source, study, forming } = nifty::load(&app, now).await?;
    let matched = nifty::match_state(&app).await?;
    let (book, levels, events, settings_version) = app
        .with(move |s| Ok((Book::load(s)?, s.levels(now.date())?, s.events(now.date())?, s.settings()?.1)))
        .await?;
    let risk_limit = account_at(&book.settings, &book.trades, &book.flows, now + Duration::minutes(1)).risk_limit;
    let expiries = app.feed.expiries();

    let last = study.candles.len().checked_sub(1);
    let sides: Vec<SideCheck> = last.map_or(vec![], |i| {
        [Side::Ce, Side::Pe].map(|side| check_side(&study, i, side, levels, &book.settings, risk_limit)).into()
    });
    let early = forming.map_or(vec![], |bar| {
        let ahead = study.preview(bar);
        let i = ahead.candles.len() - 1;
        let checks = [Side::Ce, Side::Pe].map(|side| check_side(&ahead, i, side, levels, &book.settings, risk_limit));
        checks.iter().filter(|c| c.rules[1] == Some(true) && c.rules[2] == Some(true)).map(|c| c.side).collect()
    });
    let signal = live_signal(&study, now, levels, &book.settings, risk_limit, &expiries);

    let mut reasons = Vec::new();
    if matches!(source, Source::Sample) {
        reasons.push(Reason::Sample);
    } else {
        if !matched.passed {
            reasons.push(Reason::ChartNotMatched);
        }
        // The candle before the current one should be saved a minute after it closes.
        let overdue = |c: &Candle| now - c.time > Duration::minutes(11);
        if !market_open(now) {
            reasons.push(Reason::MarketClosed);
        } else if study.candles.last().is_none_or(overdue) {
            reasons.push(Reason::DataStale);
        }
    }
    if settings_version == 1 {
        reasons.push(Reason::SettingsNeeded);
    }
    if let Some(broker) = app.feed.lot_size().filter(|lot| *lot != book.settings.lot_size) {
        reasons.push(Reason::LotSize { settings: book.settings.lot_size, broker });
    }
    let day = day_status(&book.settings, &book.trades, &book.flows, now, None);
    reasons.extend(day.blocks.into_iter().map(|block| Reason::Blocked { block }));
    let near = events.iter().filter(|e| near_event(now, e.at));
    reasons.extend(near.map(|e| Reason::Event { name: e.name.clone(), at: e.at }));
    match &signal {
        None => reasons.push(Reason::NoSetup),
        Some(s) if s.expiry.is_none() => reasons.push(Reason::NoExpiry),
        Some(_) => {}
    }

    let exits = book
        .trades
        .iter()
        .filter(|t| t.is_open() && t.void_reason.is_none() && matches!(source, Source::Live))
        .map(|t| (t.id.clone(), due_exits(t, &study.candles, now)))
        .collect();
    Ok(Json(View {
        source,
        decision: match &signal {
            Some(s) if reasons.is_empty() => match s.side {
                Side::Ce => Decision::BuyCe,
                Side::Pe => Decision::BuyPe,
            },
            _ => Decision::Wait,
        },
        reasons,
        signal,
        candle: study.candles.last().cloned(),
        sides,
        early,
        levels,
        events,
        exits,
        matched,
    }))
}

pub async fn save_levels(State(app): State<App>, Json(levels): Json<Levels>) -> Result<StatusCode, AppError> {
    let sane = |level: Option<Paise>| level.is_none_or(|l| (1_00..=10_00_000_00).contains(&l));
    let mut errors = Vec::new();
    if !sane(levels.resistance) {
        errors.push(FieldError { field: "resistance", message: "Enter a Nifty level." });
    }
    if !sane(levels.support) {
        errors.push(FieldError { field: "support", message: "Enter a Nifty level." });
    }
    if let Levels { resistance: Some(r), support: Some(s) } = levels
        && s >= r
    {
        errors.push(FieldError { field: "support", message: "Support must be below resistance." });
    }
    valid(errors)?;
    let day = (app.clock)().date();
    app.with(move |s| s.save_levels(day, levels)).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn add_event(State(app): State<App>, Json(event): Json<Event>) -> Result<StatusCode, AppError> {
    valid_id(&event.id)?;
    let event = Event { name: event.name.trim().to_owned(), ..event };
    let mut errors = Vec::new();
    if event.name.is_empty() || event.name.len() > 100 {
        errors.push(FieldError { field: "name", message: "Give the event a short name." });
    }
    if event.at.date() < (app.clock)().date() {
        errors.push(FieldError { field: "at", message: "This event is in the past." });
    }
    valid(errors)?;
    app.with(move |s| s.insert_event(&event)).await?;
    Ok(StatusCode::CREATED)
}

pub async fn delete_event(State(app): State<App>, Path(id): Path<String>) -> Result<StatusCode, AppError> {
    app.with(move |s| s.delete_event(&id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct ReplayDay {
    day: NaiveDate,
}

#[derive(Serialize)]
pub struct ReplayRow {
    time: NaiveDateTime,
    close: Paise,
    side: SideCheck,
}

#[derive(Serialize)]
pub struct Replay {
    source: Source,
    candles: usize,
    levels: Levels,
    rows: Vec<ReplayRow>,
}

/// Runs the rules over a past day. It lists each candle where the trend and pullback passed, using
/// only what was known when that candle closed. Your daily limits and events aren't replayed.
pub async fn replay(
    State(app): State<App>,
    Query(ReplayDay { day }): Query<ReplayDay>,
) -> Result<Json<Replay>, AppError> {
    let end = day.and_hms_opt(15, 30, 0).expect("valid time").min((app.clock)());
    let Nifty { source, study, .. } = nifty::load(&app, end).await?;
    let (settings, levels) = app.with(move |s| Ok((s.settings()?.0, s.levels(day)?))).await?;
    let today: Vec<usize> = (0..study.candles.len()).filter(|i| study.candles[*i].time.date() == day).collect();
    let rows = today
        .iter()
        .flat_map(|&i| {
            let study = &study;
            let settings = &settings;
            [Side::Ce, Side::Pe].into_iter().filter_map(move |side| {
                let check = check_side(study, i, side, levels, settings, settings.max_risk);
                let candle = &study.candles[i];
                let passed = check.rules[1] == Some(true) && check.rules[2] == Some(true);
                passed.then_some(ReplayRow { time: candle.time, close: candle.close, side: check })
            })
        })
        .collect();
    Ok(Json(Replay { source, candles: today.len(), levels, rows }))
}
