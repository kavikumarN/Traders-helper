//! Local web server for one trader. It has no login, so it only accepts requests that come
//! from this computer's own browser, or from the one private address in `PRIVATE_HOST`: see `known_address_only`.

mod alice;
mod error;
mod exits;
mod feed;
mod market;
mod news;
mod nifty;
mod options;
mod review;
mod signal;
mod smc;
mod store;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::{delete, get, post, put},
};
use chrono::{FixedOffset, NaiveDateTime, Utc};
use domain::{
    Account, Break, CashFlow, Comparison, DayStatus, FieldError, Moneyness, Paise, Settings, StopSize, Trade,
    TradeInput, TrailInput, TrailRules, TrialSummary, account_at, compare, day_status, in_entry_window, largest_stop,
    planned_risk, rule_breaks, trial_summary, validate_settings, validate_trade, validate_trail,
};
use serde::{Deserialize, Serialize};
use tower_http::{
    services::{ServeDir, ServeFile},
    trace::TraceLayer,
};

pub use alice::{AliceBlue, Endpoints};
pub use error::AppError;
pub use exits::{guard, round};
pub use feed::{collect, tick};
pub use news::{GDELT, GDELT_GAP, NewsFeed};
pub use store::Store;

const MAX_SCREENSHOT: usize = 8 * 1024 * 1024;

#[derive(Clone)]
pub struct App {
    store: Arc<Mutex<Store>>,
    news: NewsFeed,
    alice: AliceBlue,
    feed: feed::Feed,
    exits: exits::Exits,
    clock: fn() -> NaiveDateTime,
}

/// Current time in India, which has no daylight saving.
pub fn ist_now() -> NaiveDateTime {
    let ist = FixedOffset::east_opt(5 * 3600 + 30 * 60).expect("valid offset");
    Utc::now().with_timezone(&ist).naive_local()
}

impl App {
    pub fn new(store: Store, news: NewsFeed, alice: AliceBlue, clock: fn() -> NaiveDateTime) -> Self {
        Self { store: Arc::new(Mutex::new(store)), news, alice, feed: feed::Feed::default(), exits: exits::Exits::default(), clock }
    }

    /// Runs database work off the async threads.
    async fn with<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Store) -> Result<T, AppError> + Send + 'static,
    ) -> Result<T, AppError> {
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || {
            // A panic elsewhere rolls back its transaction, so a poisoned lock is safe to reuse.
            work(&mut store.lock().unwrap_or_else(|e| e.into_inner()))
        })
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?
    }
}

/// `private_host` is one more name the app may be opened under, always over HTTPS.
pub fn router(app: App, web_dir: Option<PathBuf>, private_host: Option<String>) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .route("/dashboard", get(dashboard))
        .route("/trades", get(list_trades).post(create_trade))
        .route("/trades/{id}", put(update_trade))
        .route("/trades/{id}/void", post(void_trade))
        .route(
            "/trades/{id}/screenshot",
            get(get_screenshot).put(put_screenshot).layer(DefaultBodyLimit::max(MAX_SCREENSHOT)),
        )
        .route("/settings", get(get_settings).put(put_settings))
        .route("/cash-flows", get(list_cash_flows).post(create_cash_flow))
        .route("/cash-flows/{id}", delete(delete_cash_flow))
        .route("/trail", post(simulate_trail))
        .route("/alice-blue", get(alice_status).put(save_alice).delete(forget_alice))
        .route("/alice-blue/login", get(alice_login))
        .route("/alice-blue/callback", get(alice_callback))
        .route("/signal", get(signal::view))
        .route("/signal/levels", put(signal::save_levels))
        .route("/signal/replay", get(signal::replay))
        .route("/events", post(signal::add_event))
        .route("/events/{id}", delete(signal::delete_event))
        .route("/options", get(options::view))
        .route("/smc", get(smc::view))
        .route("/review", get(review::view))
        .route("/review/{rule}", put(review::decide))
        .route("/exits", get(exits::view))
        .route("/exits/switches", put(exits::save_switches))
        .route("/nifty", get(nifty::view))
        .route("/nifty/checks", post(nifty::save_check).delete(nifty::clear_checks))
        .route("/nifty/import", post(nifty::import))
        .route("/stocks", get(list_stocks))
        .route("/stocks/{symbol}/chart", get(stock_chart))
        .route("/stocks/{symbol}/news", get(stock_news))
        .fallback(async || AppError::NotFound)
        .with_state(app);
    let mut router = Router::new().nest("/api", api);
    if let Some(dir) = web_dir {
        let index = ServeFile::new(dir.join("index.html"));
        router = router.fallback_service(ServeDir::new(dir).fallback(index));
    }
    router.layer(middleware::from_fn_with_state(private_host.map(Arc::from), known_address_only)).layer(
        TraceLayer::new_for_http()
            .on_response(|response: &Response, latency: Duration, _: &tracing::Span| {
                tracing::info!(status = response.status().as_u16(), ms = latency.as_millis() as u64, "response");
            })
            .make_span_with(|r: &Request| tracing::info_span!("request", method = %r.method(), path = r.uri().path())),
    )
}

fn is_local(authority: &str) -> bool {
    let host = authority.rsplit_once(':').map_or(authority, |(host, _)| host);
    matches!(host, "localhost" | "127.0.0.1")
}

/// Any website open in the browser can send requests to a local port. The Host check stops
/// DNS rebinding, and the Origin check stops other sites from writing.
async fn known_address_only(State(private_host): State<Option<Arc<str>>>, request: Request, next: Next) -> Response {
    if !is_known_address(request.headers(), private_host.as_deref()) {
        tracing::warn!("refused a request that did not come from this app");
        return AppError::Forbidden.into_response();
    }
    // Another site can also open a link here. Only Alice Blue may do that to the API, to finish a login.
    let path = request.uri().path();
    let cross_site = request.headers().get("sec-fetch-site").is_some_and(|v| v != "same-origin" && v != "none");
    if cross_site && path.starts_with("/api/") && path != "/api/alice-blue/callback" {
        tracing::warn!("refused a request from another site");
        return AppError::Forbidden.into_response();
    }
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        // The hash allows the one style the chart library adds, for its TradingView credit link.
        HeaderValue::from_static(
            "default-src 'self'; img-src 'self' blob:; frame-ancestors 'none'; \
             style-src 'self' 'sha256-3pRED1tOXas1FXFoPb9TGCjmYe9XQsmO9OV23khV2nY='",
        ),
    );
    response
}

fn is_known_address(headers: &HeaderMap, private_host: Option<&str>) -> bool {
    let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else { return false };
    let origin = headers.get(header::ORIGIN).map(|v| v.to_str().unwrap_or_default());
    if private_host == Some(host) {
        return origin.is_none_or(|o| o.strip_prefix("https://") == Some(host));
    }
    is_local(host) && origin.is_none_or(|o| o.strip_prefix("http://").is_some_and(is_local))
}

async fn health(State(app): State<App>) -> Result<&'static str, AppError> {
    app.with(Store::ping).await?;
    Ok("ok")
}

#[derive(Serialize)]
struct TradeView {
    #[serde(flatten)]
    trade: Trade,
    planned_risk: Option<Paise>,
    net: Option<Paise>,
    result_r: Option<f64>,
    breaks: Vec<Break>,
}

/// Everything the limits depend on, read in one go so the numbers agree with each other.
struct Book {
    settings: Settings,
    trades: Vec<Trade>,
    flows: Vec<CashFlow>,
}

impl Book {
    fn load(store: &mut Store) -> Result<Self, AppError> {
        Ok(Self { settings: store.settings()?.0, trades: store.trades()?, flows: store.cash_flows()? })
    }

    fn view(&self, trade: &Trade) -> TradeView {
        TradeView {
            planned_risk: planned_risk(&self.settings, &trade.input),
            net: trade.net(&self.settings),
            result_r: trade.result_r(&self.settings),
            breaks: rule_breaks(&self.settings, &self.trades, &self.flows, trade),
            trade: trade.clone(),
        }
    }

    fn views(&self) -> Vec<TradeView> {
        self.trades.iter().map(|t| self.view(t)).collect()
    }
}

#[derive(Serialize)]
struct Dashboard {
    now: NaiveDateTime,
    in_entry_window: bool,
    day: DayStatus,
    account: Account,
    trial: TrialSummary,
    stop_atm: Option<StopSize>,
    stop_itm1: Option<StopSize>,
    open_trades: Vec<TradeView>,
}

async fn dashboard(State(app): State<App>) -> Result<Json<Dashboard>, AppError> {
    let now = (app.clock)();
    let book = app.with(Book::load).await?;
    let Book { settings, trades, flows } = &book;
    let account = account_at(settings, trades, flows, now + chrono::Duration::minutes(1));
    let stop = |m| largest_stop(settings, account.risk_limit, 1, m);
    Ok(Json(Dashboard {
        now,
        in_entry_window: in_entry_window(now),
        day: day_status(settings, trades, flows, now, None),
        trial: trial_summary(settings, trades, flows),
        stop_atm: stop(Moneyness::Atm),
        stop_itm1: stop(Moneyness::Itm1),
        open_trades: trades
            .iter()
            .filter(|t| t.is_open() && t.void_reason.is_none())
            .map(|t| book.view(t))
            .collect(),
        account,
    }))
}

async fn list_trades(State(app): State<App>) -> Result<Json<Vec<TradeView>>, AppError> {
    Ok(Json(app.with(|s| Ok(Book::load(s)?.views())).await?))
}

fn valid_id(id: &str) -> Result<(), AppError> {
    let ok = id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    if ok { Ok(()) } else { Err(AppError::BadRequest("the id is not valid")) }
}

fn valid(errors: Vec<FieldError>) -> Result<(), AppError> {
    if errors.is_empty() { Ok(()) } else { Err(AppError::Invalid(errors)) }
}

#[derive(Deserialize)]
struct NewTrade {
    /// Made by the browser, so that saving twice stores one trade.
    id: String,
    #[serde(flatten)]
    input: TradeInput,
}

async fn create_trade(
    State(app): State<App>,
    Json(new): Json<NewTrade>,
) -> Result<(StatusCode, Json<TradeView>), AppError> {
    valid_id(&new.id)?;
    valid(validate_trade(&new.input, (app.clock)()))?;
    app.with(move |store| {
        let book = Book::load(store)?;
        let one_r = account_at(&book.settings, &book.trades, &book.flows, new.input.entry_at).risk_limit;
        let created = store.insert_trade(&new.id, one_r, &new.input)?;
        let status = if created { StatusCode::CREATED } else { StatusCode::OK };
        if created {
            tracing::info!(trade = new.id, "trade logged");
        }
        Ok((status, Json(Book::load(store)?.view(&store.trade(&new.id)?))))
    })
    .await
}

#[derive(Deserialize)]
struct TradeUpdate {
    version: i64,
    #[serde(flatten)]
    input: TradeInput,
}

async fn update_trade(
    State(app): State<App>,
    Path(id): Path<String>,
    Json(update): Json<TradeUpdate>,
) -> Result<Json<TradeView>, AppError> {
    valid(validate_trade(&update.input, (app.clock)()))?;
    app.with(move |store| {
        let before = store.trade(&id)?;
        let one_r = if before.input.entry_at == update.input.entry_at {
            before.one_r
        } else {
            let book = Book::load(store)?;
            account_at(&book.settings, &book.trades, &book.flows, update.input.entry_at).risk_limit
        };
        store.update_trade(&id, update.version, one_r, &update.input)?;
        tracing::info!(trade = id, "trade updated");
        Ok(Json(Book::load(store)?.view(&store.trade(&id)?)))
    })
    .await
}

#[derive(Deserialize)]
struct VoidTrade {
    version: i64,
    reason: String,
}

/// Mistaken entries are voided, not deleted, so a losing trade can't quietly disappear.
async fn void_trade(
    State(app): State<App>,
    Path(id): Path<String>,
    Json(void): Json<VoidTrade>,
) -> Result<StatusCode, AppError> {
    let reason = void.reason.trim().to_owned();
    if reason.is_empty() || reason.len() > 500 {
        return Err(AppError::BadRequest("Give a short reason for voiding this trade."));
    }
    app.with(move |store| {
        store.void_trade(&id, void.version, &reason)?;
        tracing::info!(trade = id, "trade voided");
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

async fn put_screenshot(
    State(app): State<App>,
    Path(id): Path<String>,
    bytes: Bytes,
) -> Result<StatusCode, AppError> {
    let mime = image_type(&bytes).ok_or(AppError::BadRequest("Use a PNG, JPEG or WebP image."))?;
    app.with(move |store| store.save_screenshot(&id, mime, &bytes)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_screenshot(State(app): State<App>, Path(id): Path<String>) -> Result<impl IntoResponse, AppError> {
    let (mime, bytes) = app.with(move |store| store.screenshot(&id)).await?;
    let mut headers = HeaderMap::new();
    let mime = HeaderValue::from_str(&mime).map_err(|e| AppError::Internal(e.to_string()))?;
    headers.insert(header::CONTENT_TYPE, mime);
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    Ok((headers, bytes))
}

#[derive(Serialize, Deserialize)]
struct SettingsDoc {
    version: i64,
    values: Settings,
}

async fn get_settings(State(app): State<App>) -> Result<Json<SettingsDoc>, AppError> {
    let (values, version) = app.with(Store::settings).await?;
    Ok(Json(SettingsDoc { version, values }))
}

async fn put_settings(State(app): State<App>, Json(doc): Json<SettingsDoc>) -> Result<Json<SettingsDoc>, AppError> {
    valid(validate_settings(&doc.values))?;
    app.with(move |store| {
        store.save_settings(&doc.values, doc.version)?;
        tracing::info!("settings changed");
        let (values, version) = store.settings()?;
        Ok(Json(SettingsDoc { version, values }))
    })
    .await
}

async fn list_cash_flows(State(app): State<App>) -> Result<Json<Vec<CashFlow>>, AppError> {
    Ok(Json(app.with(Store::cash_flows).await?))
}

async fn create_cash_flow(State(app): State<App>, Json(flow): Json<CashFlow>) -> Result<StatusCode, AppError> {
    valid_id(&flow.id)?;
    let today = (app.clock)().date();
    app.with(move |store| {
        let mut errors = Vec::new();
        if flow.amount == 0 || flow.amount.abs() > 100_00_00_000_00 {
            errors.push(FieldError { field: "amount", message: "Enter an amount other than zero." });
        }
        if flow.date > today {
            errors.push(FieldError { field: "date", message: "The date is in the future." });
        }
        if flow.date < store.settings()?.0.trial_start {
            errors.push(FieldError {
                field: "date",
                message: "The start capital already covers money added before the trial started.",
            });
        }
        if flow.note.len() > 500 {
            errors.push(FieldError { field: "note", message: "Keep this under 500 characters." });
        }
        valid(errors)?;
        store.insert_cash_flow(&flow)?;
        Ok(StatusCode::CREATED)
    })
    .await
}

async fn delete_cash_flow(State(app): State<App>, Path(id): Path<String>) -> Result<StatusCode, AppError> {
    app.with(move |store| store.delete_cash_flow(&id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
struct AliceView {
    #[serde(flatten)]
    status: alice::Status,
    feed: feed::Health,
}

async fn alice_status(State(app): State<App>) -> Result<Json<AliceView>, AppError> {
    Ok(Json(AliceView { status: app.alice.status((app.clock)().date()), feed: feed::health(&app).await? }))
}

#[derive(Deserialize)]
struct AliceApp {
    app_code: String,
    api_secret: String,
}

async fn save_alice(State(app): State<App>, Json(input): Json<AliceApp>) -> Result<StatusCode, AppError> {
    let (code, secret) = (input.app_code.trim(), input.api_secret.trim());
    let usable = |text: &str| (1..=300).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_graphic());
    let mut errors = Vec::new();
    if !usable(code) {
        errors.push(FieldError { field: "app_code", message: "Paste the app code from Alice Blue, with no spaces." });
    }
    if !usable(secret) {
        errors.push(FieldError { field: "api_secret", message: "Paste the API secret from Alice Blue, with no spaces." });
    }
    valid(errors)?;
    app.alice.save_app(code, secret)?;
    tracing::info!("Alice Blue app saved");
    Ok(StatusCode::NO_CONTENT)
}

async fn forget_alice(State(app): State<App>) -> Result<StatusCode, AppError> {
    app.alice.forget()?;
    tracing::info!("Alice Blue app removed");
    Ok(StatusCode::NO_CONTENT)
}

async fn alice_login(State(app): State<App>) -> Result<Redirect, AppError> {
    Ok(Redirect::to(&app.alice.login_page()?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AliceReply {
    #[serde(default)]
    user_id: String,
    #[serde(default)]
    auth_code: String,
}

/// Alice Blue sends the browser here after a login. Moving on at once keeps the code out of the
/// address bar, and Settings then shows whether it worked.
async fn alice_callback(State(app): State<App>, Query(reply): Query<AliceReply>) -> Redirect {
    app.alice.finish_login(&reply.user_id, &reply.auth_code, (app.clock)().date()).await;
    if app.alice.is_connected((app.clock)().date()) {
        // Starts the first download now instead of at the next minute.
        tokio::spawn(async move { feed::tick(&app).await });
    }
    Redirect::to("/?screen=settings")
}

async fn list_stocks(State(app): State<App>) -> Result<Json<market::Quotes>, AppError> {
    Ok(Json(market::quotes(&app).await?))
}

#[derive(Deserialize)]
struct ChartQuery {
    interval: market::Interval,
}

async fn stock_chart(
    State(app): State<App>,
    Path(symbol): Path<String>,
    Query(query): Query<ChartQuery>,
) -> Result<Json<market::Chart>, AppError> {
    let stock = market::find(&symbol).ok_or(AppError::NotFound)?;
    Ok(Json(market::chart(&app, stock, query.interval).await?))
}

async fn stock_news(State(app): State<App>, Path(symbol): Path<String>) -> Result<Json<news::News>, AppError> {
    let stock = market::find(&symbol).ok_or(AppError::NotFound)?;
    Ok(Json(app.news.for_stock(stock).await?))
}

#[derive(Serialize)]
struct TrailResult {
    #[serde(flatten)]
    comparison: Comparison,
    quantity: i64,
    quick_net: Paise,
    fixed_net: Paise,
    trailing_net: Paise,
    both_net: Paise,
}

/// A what-if on candles the trader typed in, for one lot. It saves nothing and touches no order.
async fn simulate_trail(State(app): State<App>, Json(input): Json<TrailInput>) -> Result<Json<TrailResult>, AppError> {
    valid(validate_trail(&input))?;
    let (settings, _) = app.with(Store::settings).await?;
    let quantity = settings.lot_size;
    let comparison = compare(&input, settings.breakeven_charges(quantity, input.entry), TrailRules::default());
    let net = |exit: Paise| (exit - input.entry) * quantity - settings.charges(quantity, input.entry, exit);
    Ok(Json(TrailResult {
        quantity,
        quick_net: net(comparison.quick.exit),
        fixed_net: net(comparison.fixed.exit),
        trailing_net: net(comparison.trailing.exit),
        both_net: net(comparison.both.exit),
        comparison,
    }))
}
