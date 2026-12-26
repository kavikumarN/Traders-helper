//! The live NIFTY option chain. There are no sample options: made-up premiums would only mislead.

use axum::{
    Json,
    extract::{Query, State},
};
use chrono::{Duration, NaiveDate, NaiveDateTime};
use domain::{ChainView, OptionPrice, StrikePrices, chain_view, expiry_ok};
use serde::{Deserialize, Serialize};

use crate::{
    App,
    alice::{Leg, Strike},
    error::AppError,
    feed::{NIFTY_INDEX, market_open},
};

const SPOT_AGE: Duration = Duration::minutes(5);

#[derive(Deserialize)]
pub struct Wanted {
    expiry: Option<NaiveDate>,
}

#[derive(Serialize)]
pub struct View {
    /// When these prices were true. Outside market hours, that's the end of the last session.
    as_of: NaiveDateTime,
    expiries: Vec<NaiveDate>,
    expiry: NaiveDate,
    /// Whether the trader's expiry rule allows buying this one now.
    expiry_ok: bool,
    lot_size: i64,
    delta_atm: f64,
    delta_itm1: f64,
    #[serde(flatten)]
    chain: ChainView,
}

pub async fn view(State(app): State<App>, Query(wanted): Query<Wanted>) -> Result<Json<View>, AppError> {
    let now = (app.clock)();
    if !app.alice.is_set_up() {
        return Err(AppError::BadRequest("Connect Alice Blue in Settings to see options. There are no sample prices here."));
    }
    let settings = app.with(|s| Ok(s.settings()?.0)).await?;
    let expiries = app.feed.expiries();
    let by_rule = expiries.iter().copied().filter(|day| expiry_ok(&settings, now, *day)).max();
    let expiry = match wanted.expiry {
        Some(day) if expiries.contains(&day) => day,
        Some(_) => return Err(AppError::BadRequest("That expiry isn't listed.")),
        None => by_rule.or(expiries.first().copied()).ok_or_else(|| {
            if app.alice.is_connected(now.date()) {
                AppError::Upstream("Loading the list of expiries from Alice Blue.".into())
            } else {
                AppError::LoginNeeded
            }
        })?,
    };
    let (fetched_at, strikes) = app.feed.chain(&app, expiry, now).await?;
    if strikes.is_empty() {
        return Err(AppError::Upstream("Alice Blue sent no options for this expiry.".into()));
    }
    let as_of = if market_open(now) {
        fetched_at
    } else {
        app.feed.last_candle(NIFTY_INDEX).map_or(fetched_at, |at| at + Duration::minutes(1))
    };
    // The last closed minute, unless candles have stopped arriving.
    let candles = app.with(move |s| s.minutes(NIFTY_INDEX, as_of - SPOT_AGE, as_of)).await?;
    let spot = candles.last().map(|c| c.close);
    let prices: Vec<StrikePrices> = strikes.iter().map(prices).collect();
    Ok(Json(View {
        as_of,
        expiry,
        expiry_ok: expiry_ok(&settings, now, expiry),
        expiries: expiries.into_iter().take(4).collect(),
        lot_size: settings.lot_size,
        delta_atm: settings.delta_atm,
        delta_itm1: settings.delta_itm1,
        chain: chain_view(&prices, spot, as_of, expiry.and_hms_opt(15, 30, 0).expect("valid time")),
    }))
}

fn prices(strike: &Strike) -> StrikePrices {
    let leg = |l: &Leg| OptionPrice {
        last: l.last,
        previous_close: l.previous_close,
        oi: l.oi,
        previous_oi: l.previous_oi,
    };
    StrikePrices { strike: strike.strike, ce: leg(&strike.ce), pe: leg(&strike.pe) }
}
