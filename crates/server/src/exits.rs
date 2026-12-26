//! Auto target and auto trailing stop for open trades. This is the only code that changes a real
//! order. It never opens a trade and never adds an order: it modifies the one stop order the trader
//! already placed, and does nothing at all unless that order matches the logged trade exactly.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration as StdDuration,
};

use axum::{Json, extract::State, http::StatusCode};
use chrono::{Duration, NaiveDateTime, NaiveTime};
use domain::{Candle, ExitNow, ExitPlan, Mode, Paise, Settings, Side, Step, Trade, TrailRules, next_step};
use serde::{Deserialize, Serialize};

use crate::{
    App,
    alice::{NewTerms, Order, OrderKind, Segment},
    error::AppError,
    feed::market_open,
};

const EVERY: StdDuration = StdDuration::from_secs(5);
/// The last price before a 5-minute mark counts as the close only if it's this fresh.
const CLOSE_AGE: Duration = Duration::seconds(15);
const PRICE_AGE: Duration = Duration::minutes(2);
const CLOCK_ERROR: Duration = Duration::seconds(30);
/// A change that Alice Blue didn't carry out is tried again after this long, and only a few times.
const RETRY: Duration = Duration::seconds(60);
/// Putting a stop back is tried sooner and never given up, because the trade has no stop until it works.
const RESTORE_RETRY: Duration = Duration::seconds(10);
const TRIES: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Switches {
    pub target: bool,
    pub trailing: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExitState {
    pub option: String,
    pub token: String,
    pub stop: Paise,
    pub gap: Paise,
    pub best_close: Option<Paise>,
    pub last_close: Option<Paise>,
    pub at_target: bool,
    pub finished: bool,
}

#[derive(Debug, Serialize)]
pub struct LogLine {
    pub trade_id: String,
    pub at: NaiveDateTime,
    pub real: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
struct Status {
    at: NaiveDateTime,
    price: Option<Paise>,
    message: String,
    /// The app can't look after this trade, so the trader has to.
    needs_you: bool,
}

/// A change that was sent, until the order book shows it.
#[derive(Clone, Copy)]
struct Try {
    step: Step,
    /// The stop in force when it was sent.
    stop: Paise,
    at: NaiveDateTime,
    count: u32,
}

#[derive(Default)]
struct Memory {
    status: HashMap<String, Status>,
    prices: HashMap<String, (NaiveDateTime, Paise)>,
    tries: HashMap<String, Try>,
}

#[derive(Clone, Default)]
pub struct Exits {
    memory: Arc<Mutex<Memory>>,
    /// Held during a round, so two rounds can't change the same order.
    busy: Arc<tokio::sync::Mutex<()>>,
}

impl Exits {
    fn memory(&self) -> MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Runs until the app stops.
pub async fn guard(app: App) {
    loop {
        round(&app, (app.clock)()).await;
        tokio::time::sleep(EVERY).await;
    }
}

/// Looks once at every open trade from today.
pub async fn round(app: &App, now: NaiveDateTime) {
    let _busy = app.exits.busy.lock().await;
    if !market_open(now) || !app.alice.is_connected(now.date()) {
        app.exits.memory().status.clear();
        return;
    }
    let loaded = app.with(|s| Ok((s.settings()?.0, s.switches()?, s.trades()?))).await;
    let (settings, switches, trades) = match loaded {
        Ok(loaded) => loaded,
        Err(error) => return tracing::error!(%error, "auto exits can't read the trade log"),
    };
    let open: Vec<&Trade> = trades
        .iter()
        .filter(|t| t.is_open() && t.void_reason.is_none() && t.input.entry_at.date() == now.date() && t.input.entry_at <= now)
        .collect();
    app.exits.memory().status.retain(|id, _| open.iter().any(|t| t.id == *id));
    let live = open.iter().filter(|t| t.is_live()).count();
    for trade in open {
        let result = if trade.is_live() && live > 1 {
            Err(AppError::BadRequest("More than one live trade is open, so the app won't choose which order to change."))
        } else {
            look_after(app, trade, &settings, switches, now).await
        };
        let (message, needs_you) = match result {
            Ok(message) => (message, false),
            Err(error) => (error.to_string(), true),
        };
        let price = app.exits.memory().prices.get(&trade.id).map(|(_, price)| *price);
        let status = Status { at: now, price, message: message.clone(), needs_you };
        let before = app.exits.memory().status.insert(trade.id.clone(), status);
        // A lasting problem is logged once, not every five seconds.
        if needs_you && before.is_none_or(|b| b.message != message) {
            log(app, trade, now, message).await;
        }
    }
}

async fn log(app: &App, trade: &Trade, now: NaiveDateTime, message: String) {
    tracing::info!(trade = trade.id, message, "auto exit");
    let line = LogLine { trade_id: trade.id.clone(), at: now, real: trade.is_live(), message };
    if let Err(error) = app.with(move |s| s.log_exit(&line)).await {
        tracing::error!(%error, "can't save the auto exit log");
    }
}

async fn save(app: &App, trade: &Trade, state: &ExitState) -> Result<(), AppError> {
    let (id, state) = (trade.id.clone(), state.clone());
    app.with(move |s| s.save_exit_state(&id, &state)).await
}

fn rupees(price: Paise) -> String {
    format!("{}.{:02}", price / 100, price % 100)
}

fn refuse(message: impl Into<String>) -> AppError {
    AppError::Upstream(message.into())
}

/// Returns what to show for the trade. An error means the app is leaving it alone.
async fn look_after(
    app: &App,
    trade: &Trade,
    settings: &Settings,
    switches: Switches,
    now: NaiveDateTime,
) -> Result<String, AppError> {
    let t = &trade.input;
    let first_stop = t.stop_premium.ok_or_else(|| refuse("This trade has no premium stop in the log."))?;
    let mut state = load_state(app, trade, first_stop, now).await?;
    if state.finished {
        return Ok("The paper exit is done. Close this trade in the log.".into());
    }
    let paper = t.mode == Mode::Paper;
    // With both switches off nothing is asked about orders, unless a stop still has to be put back.
    if !paper && !switches.target && !switches.trailing && !state.at_target {
        return Ok("Both switches are off, so the app isn't touching your order.".into());
    }
    let price = latest_price(app, trade, &mut state, now).await?;

    let rules = TrailRules::default();
    // Paper trades always follow the full plan, which is how it gets proven.
    let (use_target, trailing) = if paper { (true, true) } else { (switches.target, switches.trailing) };
    let target = match (use_target, trailing) {
        (true, true) => Some(rules.far_target_price(t.entry_premium, first_stop)),
        (true, false) => {
            Some(t.target_premium.ok_or_else(|| refuse("Auto target is on, but this trade has no premium target in the log."))?)
        }
        (false, _) => None,
    };
    let charges = settings.breakeven_charges(t.quantity(), t.entry_premium);
    let plan = ExitPlan { entry: t.entry_premium, first_stop, target, trailing, charges, rules };
    if paper { follow_paper(app, trade, &plan, state, price, now).await } else { change_real(app, trade, &plan, state, price, now).await }
}

async fn load_state(app: &App, trade: &Trade, first_stop: Paise, now: NaiveDateTime) -> Result<ExitState, AppError> {
    let t = &trade.input;
    let side = if t.side == Side::Ce { "CE" } else { "PE" };
    let name = format!("{} {} {side}", t.expiry, t.strike);
    // A paper trade keeps its own stop here, so correcting its entry or stop starts it again. A real
    // trade's stop is always read from the order.
    let option = match t.mode {
        Mode::Paper => format!("{name} paper {} {first_stop}", t.entry_premium),
        Mode::Live => format!("{name} live"),
    };
    let id = trade.id.clone();
    let saved = app.with(move |s| s.exit_state(&id)).await?;
    if let Some(state) = saved.filter(|s| s.option == option) {
        return Ok(state);
    }
    let (_, strikes) = app.feed.chain(app, t.expiry, now).await?;
    let strike = strikes.into_iter().find(|s| s.strike == t.strike);
    let strike = strike.ok_or_else(|| refuse(format!("Alice Blue's option chain has no {name}.")))?;
    let token = if t.side == Side::Ce { strike.ce.token } else { strike.pe.token };
    let state = ExitState {
        option,
        token,
        stop: first_stop,
        gap: 0,
        best_close: None,
        last_close: None,
        at_target: false,
        finished: false,
    };
    save(app, trade, &state).await?;
    Ok(state)
}

/// Reads the option's price, and records a 5-minute close whenever a 5-minute mark has passed.
async fn latest_price(app: &App, trade: &Trade, state: &mut ExitState, now: NaiveDateTime) -> Result<Paise, AppError> {
    let mut quotes = app.alice.quotes(&[(Segment::Option, &state.token)], now.date()).await?;
    let quote = quotes.remove(&state.token).filter(|q| q.last > 0);
    let quote = quote.ok_or_else(|| refuse("Alice Blue sent no price for this option."))?;
    let time = ["%H:%M", "%H:%M:%S"].iter().find_map(|format| NaiveTime::parse_from_str(&quote.time, format).ok());
    let time = time.ok_or_else(|| refuse("Alice Blue didn't say how old the option's price is, so nothing is changed."))?;
    let traded = now.date().and_time(time);
    // Docker's clock can fall behind while the computer sleeps, which would make old prices look new.
    if traded - now > CLOCK_ERROR {
        return Err(refuse(format!(
            "The option last traded at {}, but the app's clock says {}. Restart Docker to correct the clock.",
            quote.time,
            now.format("%H:%M")
        )));
    }
    if now - traded > PRICE_AGE {
        return Err(refuse(format!("The option's last price is from {}, so nothing is changed.", quote.time)));
    }
    let before = app.exits.memory().prices.insert(trade.id.clone(), (now, quote.last));
    let mark = Candle::bucket(5, now);
    if let Some((at, close)) = before
        && at < mark
        && mark - at <= CLOSE_AGE
    {
        state.last_close = Some(close);
        state.best_close = state.best_close.max(Some(close));
        save(app, trade, state).await?;
    }
    Ok(quote.last)
}

fn view_of(state: &ExitState, price: Paise) -> ExitNow {
    ExitNow {
        stop: state.stop,
        at_target: state.at_target,
        best_close: state.best_close,
        last_close: state.last_close,
        price,
    }
}

async fn follow_paper(
    app: &App,
    trade: &Trade,
    plan: &ExitPlan,
    mut state: ExitState,
    price: Paise,
    now: NaiveDateTime,
) -> Result<String, AppError> {
    let message = if price <= state.stop {
        state.finished = true;
        format!("Paper: the stop at {} was reached with the price at {}.", rupees(state.stop), rupees(price))
    } else {
        match next_step(plan, &view_of(&state, price)) {
            Step::SellAtTarget(target) => {
                state.finished = true;
                format!("Paper: would sell at the target, {}.", rupees(target))
            }
            Step::RaiseStop(stop) => {
                let from = std::mem::replace(&mut state.stop, stop);
                format!("Paper: would raise the stop from {} to {}.", rupees(from), rupees(stop))
            }
            Step::Hold | Step::RestoreStop(_) => return Ok(format!("Paper: watching. Stop at {}.", rupees(state.stop))),
        }
    };
    save(app, trade, &state).await?;
    log(app, trade, now, message.clone()).await;
    Ok(message)
}

/// The one open sell order for this option, if it's exactly the exit for this trade.
fn exit_order<'a>(orders: &'a [Order], token: &str, quantity: i64) -> Result<&'a Order, AppError> {
    let ours: Vec<&Order> = orders.iter().filter(|o| o.is_open && o.is_sell && o.token == token).collect();
    match ours.as_slice() {
        [] => Err(refuse("No open sell order for this option at Alice Blue. Place your stop there, or close this trade in the log.")),
        [order] if order.quantity != quantity || order.filled != 0 => Err(refuse(format!(
            "Your exit order is for {} units with {} filled, but this trade is for {quantity}. The app isn't touching it.",
            order.quantity, order.filled
        ))),
        [order] => Ok(order),
        _ => Err(refuse("There's more than one open sell order for this option. The app isn't touching any of them.")),
    }
}

async fn change_real(
    app: &App,
    trade: &Trade,
    plan: &ExitPlan,
    mut state: ExitState,
    price: Paise,
    now: NaiveDateTime,
) -> Result<String, AppError> {
    let today = now.date();
    let quantity = trade.input.quantity();
    // Read again before every change: the trader may have moved or cancelled the order by hand.
    let orders = app.alice.orders(today).await?;
    let has_order = orders.iter().any(|o| o.is_open && o.is_sell && o.token == state.token);
    if !has_order && app.alice.net_quantity(&state.token, today).await? == Some(0) {
        // Never suggest a stop here: with nothing held, another sell order would open a short position.
        return Ok("Alice Blue shows this option is sold. Close the trade in the log.".into());
    }
    let order = exit_order(&orders, &state.token, quantity)?;
    let seen = state.clone();
    match order.kind {
        OrderKind::StopLimit { .. } if !order.is_waiting => {
            return Err(refuse("Your stop has triggered but isn't filled, so the app isn't touching it. Check it at Alice Blue now."));
        }
        OrderKind::StopLimit { trigger, limit } if trigger >= limit && limit > 0 => {
            (state.stop, state.gap, state.at_target) = (trigger, trigger - limit, false);
        }
        OrderKind::Limit if state.at_target => {}
        _ => return Err(refuse("Your exit order isn't a stop-limit (SL) order, so the app isn't touching it.")),
    }
    if state != seen {
        save(app, trade, &state).await?;
    }

    let step = next_step(plan, &view_of(&state, price));
    if step == Step::Hold {
        app.exits.memory().tries.remove(&trade.id);
    }
    let stop_terms = |stop: Paise| NewTerms::StopLimit { trigger: stop, limit: (stop - state.gap).max(5) };
    let (terms, message) = match step {
        Step::Hold if state.at_target => return Ok("Selling at the target.".into()),
        Step::Hold => return Ok(format!("Watching. Your stop is at {}.", rupees(state.stop))),
        Step::RaiseStop(stop) => {
            (stop_terms(stop), format!("Asked Alice Blue to raise the stop from {} to {}.", rupees(state.stop), rupees(stop)))
        }
        Step::SellAtTarget(target) => {
            (NewTerms::Limit { price: target }, format!("Target reached. Asked Alice Blue to change the stop to a sell order at {}.", rupees(target)))
        }
        Step::RestoreStop(stop) => {
            (stop_terms(stop), format!("The target order didn't fill. Asked Alice Blue to put the stop back at {}.", rupees(stop)))
        }
    };
    allow_try(app, trade, step, state.stop, now)?;
    let held = app.alice.net_quantity(&state.token, today).await?;
    if held != Some(quantity) {
        return Err(refuse(format!(
            "Alice Blue shows {} units of this option held, not {quantity}. The app isn't touching your order.",
            held.unwrap_or_default()
        )));
    }
    if matches!(step, Step::SellAtTarget(_)) {
        // Saved first, so that a crash in between can't leave a limit order nobody recognises.
        state.at_target = true;
        save(app, trade, &state).await?;
    }
    app.alice.modify_order(order, terms, today).await?;
    log(app, trade, now, message.clone()).await;
    Ok(message)
}

/// The order book, not Alice Blue's reply, says whether a change happened. If the same change is still
/// needed, it's sent again after a pause, and given up after a few tries.
fn allow_try(app: &App, trade: &Trade, step: Step, stop: Paise, now: NaiveDateTime) -> Result<(), AppError> {
    let mut memory = app.exits.memory();
    // The price behind a step moves all the time, so only its kind says whether it's the same change.
    let same = |t: &&Try| std::mem::discriminant(&t.step) == std::mem::discriminant(&step) && t.stop == stop;
    let restoring = matches!(step, Step::RestoreStop(_));
    let retry = if restoring { RESTORE_RETRY } else { RETRY };
    let count = match memory.tries.get(&trade.id).filter(same) {
        Some(t) if t.count >= TRIES && !restoring => {
            return Err(refuse("Alice Blue isn't carrying out the change. Check your exit order there now."));
        }
        Some(t) if now - t.at < retry && restoring => {
            return Err(refuse("There may be no stop on this trade. The app is still asking Alice Blue to put it back. Check it there now."));
        }
        Some(t) if now - t.at < retry => return Err(refuse("Waiting for Alice Blue to carry out the last change.")),
        Some(t) => t.count + 1,
        None => 1,
    };
    memory.tries.insert(trade.id.clone(), Try { step, stop, at: now, count });
    Ok(())
}

#[derive(Serialize)]
pub struct View {
    /// Without a login for today, nothing here is running.
    connected: bool,
    switches: Switches,
    trades: Vec<TradeStatus>,
    log: Vec<LogLine>,
}

#[derive(Serialize)]
struct TradeStatus {
    trade_id: String,
    #[serde(flatten)]
    status: Status,
}

pub async fn view(State(app): State<App>) -> Result<Json<View>, AppError> {
    let (switches, log) = app.with(|s| Ok((s.switches()?, s.exit_log()?))).await?;
    let trades = app
        .exits
        .memory()
        .status
        .iter()
        .map(|(id, status)| TradeStatus { trade_id: id.clone(), status: status.clone() })
        .collect();
    let connected = app.alice.is_connected((app.clock)().date());
    Ok(Json(View { connected, switches, trades, log }))
}

pub async fn save_switches(State(app): State<App>, Json(switches): Json<Switches>) -> Result<StatusCode, AppError> {
    app.with(move |s| s.save_switches(switches)).await?;
    tracing::info!(switches.target, switches.trailing, "auto exit switches changed");
    Ok(StatusCode::NO_CONTENT)
}
