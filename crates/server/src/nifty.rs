//! The Nifty spot chart that the rules read, and the check that it agrees with TradingView.
//! NSE publishes no index volume, so it's the 50 stocks' volume added up, as TradingView does.

use std::collections::{BTreeMap, HashMap};

use axum::{Json, extract::State};
use chrono::{DateTime, Duration, FixedOffset, NaiveDate, NaiveDateTime};
use domain::{Answers, Candle, Study};
use serde::{Deserialize, Serialize};

use crate::{
    App,
    error::AppError,
    feed::{NIFTY_50, NIFTY_INDEX, in_session},
    market::{Chart, Interval, Source, sample_candles},
};

const HISTORY_DAYS: i64 = 21;
/// EMA 50 needs this many candles before its starting point stops mattering.
const WARM_UP: usize = 150;
const MIN_DAYS: usize = 5;
const MIN_PER_DAY: usize = 10;
const MIN_AGREEMENT: f64 = 0.95;

pub struct Nifty {
    pub source: Source,
    pub study: Study,
    /// The candle still being built. It never counts as a signal.
    pub forming: Option<Candle>,
}

pub async fn load(app: &App, now: NaiveDateTime) -> Result<Nifty, AppError> {
    if !app.alice.is_set_up() {
        let mut candles = sample_candles(NIFTY_INDEX, now.date());
        candles.drain(..candles.len().saturating_sub(15 * 75));
        let complete = vec![true; candles.len()];
        return Ok(Nifty { source: Source::Sample, study: Study::new(candles, &complete), forming: None });
    }
    let from = now - Duration::days(HISTORY_DAYS);
    let (minutes, volumes, last_minutes) = app
        .with(move |s| Ok((s.minutes(NIFTY_INDEX, from, now)?, s.volumes(&NIFTY_50, from, now)?, s.last_minutes()?)))
        .await?;
    let Some(last) = minutes.last().map(|c| c.time) else {
        return Err(if app.alice.is_connected(now.date()) {
            AppError::Upstream("Nifty candles are still loading. The first download takes about a minute.".into())
        } else {
            AppError::LoginNeeded
        });
    };

    let mut by_bar: HashMap<NaiveDateTime, (i64, i64)> = HashMap::new();
    for (time, volume, stocks) in volumes {
        let bar = by_bar.entry(Candle::bucket(5, time)).or_default();
        *bar = (bar.0 + volume, bar.1.max(stocks));
    }
    // The index arrives before the 50 stocks, so the newest candle can hold only part of its volume.
    let volume_until = NIFTY_50.iter().map(|s| last_minutes.get(*s).copied()).min().flatten();
    let mut candles = Candle::every(5, &minutes);
    let mut complete = Vec::with_capacity(candles.len());
    for candle in &mut candles {
        let (volume, stocks) = by_bar.get(&candle.time).copied().unwrap_or_default();
        candle.volume = volume;
        let all_in = volume_until.is_some_and(|until| until >= candle.time + Duration::minutes(4));
        complete.push(stocks == NIFTY_50.len() as i64 && all_in);
    }
    // The last candle has closed only once its fifth minute is saved, or the session has moved on.
    let open = candles.last().is_some_and(|c| last < c.time + Duration::minutes(4) && now < c.time + Duration::minutes(10));
    let forming = if open { candles.pop() } else { None };
    complete.truncate(candles.len());
    Ok(Nifty { source: Source::Live, study: Study::new(candles, &complete), forming })
}

#[derive(Debug, Clone, Serialize)]
pub struct Match {
    /// Days with enough compared candles.
    days: usize,
    compared: usize,
    agreed: usize,
    pub passed: bool,
    needed_days: usize,
}

pub async fn match_state(app: &App) -> Result<Match, AppError> {
    let checks = app.with(|s| s.chart_checks()).await?;
    let mut per_day: BTreeMap<NaiveDate, usize> = BTreeMap::new();
    for (time, _) in &checks {
        *per_day.entry(time.date()).or_default() += 1;
    }
    let days = per_day.values().filter(|n| **n >= MIN_PER_DAY).count();
    let agreed = checks.iter().filter(|(_, agrees)| *agrees).count();
    Ok(Match {
        days,
        compared: checks.len(),
        agreed,
        passed: days >= MIN_DAYS && agreed as f64 >= checks.len() as f64 * MIN_AGREEMENT,
        needed_days: MIN_DAYS,
    })
}

#[derive(Serialize)]
pub struct View {
    #[serde(flatten)]
    chart: Chart,
    forming: Option<Candle>,
    average_volume: Vec<Option<f64>>,
    answers: Vec<Option<Answers>>,
    checks: HashMap<NaiveDateTime, bool>,
    #[serde(rename = "match")]
    matched: Match,
}

pub async fn view(State(app): State<App>) -> Result<Json<View>, AppError> {
    let Nifty { source, study, forming } = load(&app, (app.clock)()).await?;
    let checks = app.with(|s| s.chart_checks()).await?.into_iter().collect();
    let answers = (0..study.candles.len()).map(|i| study.answers(i)).collect();
    let average_volume = study.average_volume.clone();
    let mut chart = Chart::new(source, Interval::FiveMinutes, study.candles);
    chart.vwap = Some(study.vwap);
    Ok(Json(View { chart, forming, average_volume, answers, checks, matched: match_state(&app).await? }))
}

fn require_live(app: &App) -> Result<(), AppError> {
    if app.alice.is_set_up() { Ok(()) } else { Err(AppError::BadRequest("Connect Alice Blue first. Sample candles can't match your chart.")) }
}

#[derive(Deserialize)]
pub struct Check {
    time: NaiveDateTime,
    agrees: bool,
}

/// One candle compared by eye.
pub async fn save_check(State(app): State<App>, Json(check): Json<Check>) -> Result<Json<Match>, AppError> {
    require_live(&app)?;
    let study = load(&app, (app.clock)()).await?.study;
    study
        .position(check.time)
        .and_then(|i| study.answers(i))
        .ok_or(AppError::BadRequest("That candle isn't ready to compare."))?;
    app.with(move |s| s.save_chart_checks(&[(check.time, check.agrees)])).await?;
    Ok(Json(match_state(&app).await?))
}

pub async fn clear_checks(State(app): State<App>) -> Result<Json<Match>, AppError> {
    app.with(|s| s.clear_chart_checks()).await?;
    Ok(Json(match_state(&app).await?))
}

#[derive(Serialize)]
pub struct Difference {
    time: NaiveDateTime,
    ours: Answers,
    theirs: Answers,
    our_close: i64,
    their_close: i64,
    our_vwap: Option<f64>,
    their_vwap: Option<f64>,
    our_volume: i64,
    their_volume: i64,
}

#[derive(Serialize)]
pub struct Import {
    compared: usize,
    agreed: usize,
    differences: Vec<Difference>,
    #[serde(rename = "match")]
    matched: Match,
}

/// Compares every candle in a file downloaded from TradingView.
pub async fn import(State(app): State<App>, file: String) -> Result<Json<Import>, AppError> {
    require_live(&app)?;
    let theirs = read_file(&file).map_err(AppError::BadRequest)?;
    let ours = load(&app, (app.clock)()).await?.study;
    let mut checks = Vec::new();
    let mut differences = Vec::new();
    for j in WARM_UP..theirs.candles.len() {
        let time = theirs.candles[j].time;
        let Some(i) = ours.position(time).filter(|i| *i >= WARM_UP) else { continue };
        let Some((mine, other)) = ours.answers(i).zip(theirs.answers(j)) else { continue };
        checks.push((time, mine == other));
        if mine != other {
            differences.push(Difference {
                time,
                ours: mine,
                theirs: other,
                our_close: ours.candles[i].close,
                their_close: theirs.candles[j].close,
                our_vwap: ours.vwap[i],
                their_vwap: theirs.vwap[j],
                our_volume: ours.candles[i].volume,
                their_volume: theirs.candles[j].volume,
            });
        }
    }
    if checks.is_empty() {
        return Err(AppError::BadRequest(
            "No candles could be compared. The file must hold 5-minute Nifty candles from the last 3 weeks, \
             and the first 2 days only warm up the averages.",
        ));
    }
    let (compared, agreed) = (checks.len(), checks.len() - differences.len());
    app.with(move |s| s.save_chart_checks(&checks)).await?;
    tracing::info!(compared, agreed, "TradingView file compared");
    differences.truncate(50);
    Ok(Json(Import { compared, agreed, differences, matched: match_state(&app).await? }))
}

/// Reads TradingView's "Download chart data" file. It needs the VWAP and Volume columns. The EMAs are
/// worked out from the file's closes, because its three EMA columns can carry the same name.
fn read_file(text: &str) -> Result<Study, &'static str> {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    let header: Vec<String> = lines.next().unwrap_or_default().split(',').map(|h| h.trim().to_lowercase()).collect();
    let column = |name: &str| header.iter().position(|h| h == name);
    let (Some(time), Some(open), Some(high), Some(low), Some(close)) =
        (column("time"), column("open"), column("high"), column("low"), column("close"))
    else {
        return Err("This isn't a TradingView chart file: it has no time, open, high, low and close columns.");
    };
    let vwap = column("vwap").ok_or("The file has no VWAP column. Add VWAP to the chart, then download it again.")?;
    let volume = column("volume").ok_or("The file has no Volume column. Add Volume to the chart, then download it again.")?;

    let mut rows = Vec::new();
    for line in lines.filter(|l| !l.trim().is_empty()) {
        let cells: Vec<&str> = line.split(',').map(str::trim).collect();
        let number = |i: usize| cells.get(i).and_then(|c| c.parse::<f64>().ok()).filter(|n| n.is_finite());
        let paise = |i: usize| number(i).map(|n| (n * 100.0).round() as i64);
        let row = (|| {
            let candle = Candle {
                time: read_time(cells.get(time)?)?,
                open: paise(open)?,
                high: paise(high)?,
                low: paise(low)?,
                close: paise(close)?,
                volume: number(volume)? as i64,
            };
            Some((candle, number(vwap).map(|v| v * 100.0)))
        })();
        rows.extend(row.filter(|(c, _)| in_session(c.time)));
    }
    rows.sort_by_key(|(c, _)| c.time);
    rows.dedup_by_key(|(c, _)| c.time);
    if !rows.windows(2).any(|w| w[1].0.time - w[0].0.time == Duration::minutes(5)) {
        return Err("The file doesn't hold 5-minute candles. Set the chart to 5 minutes, then download it again.");
    }
    let (candles, vwap): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
    let complete = vec![true; candles.len()];
    Ok(Study::new(candles, &complete).with_vwap(vwap))
}

/// TradingView writes either seconds since 1970 or a date with its time zone.
fn read_time(text: &str) -> Option<NaiveDateTime> {
    let ist = FixedOffset::east_opt(330 * 60)?;
    let at = match text.parse::<i64>() {
        Ok(seconds) => DateTime::from_timestamp(seconds, 0)?.fixed_offset(),
        Err(_) => DateTime::parse_from_rfc3339(text).ok()?,
    };
    Some(at.with_timezone(&ist).naive_local())
}
