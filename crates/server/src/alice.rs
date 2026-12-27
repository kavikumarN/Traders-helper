//! Alice Blue's ANT API. The app code and secret are typed in on the Settings screen and stay in one
//! file in the data folder. Log lines never include the secret, login codes or session.

use std::{
    collections::HashMap,
    fs, io,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use chrono::{Days, NaiveDate, NaiveDateTime};
use domain::{Candle, Paise};
use reqwest::{RequestBuilder, StatusCode, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::error::AppError;

const TIMEOUT: Duration = Duration::from_secs(15);
/// The Data API allows 300 requests a minute, so this leaves room to spare.
const GAP: Duration = Duration::from_millis(210);
const LOGIN_WINDOW: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone)]
pub struct Endpoints {
    pub api: String,
    pub login: String,
    pub contracts: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            api: "https://a3.aliceblueonline.com".into(),
            login: "https://ant.aliceblueonline.com/".into(),
            contracts: "https://v2api.aliceblueonline.com/restpy/static/contract_master/V2".into(),
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Access {
    app_code: String,
    api_secret: String,
    session: Option<Session>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Session {
    token: String,
    client_id: String,
    /// Sessions last for one trading day.
    day: NaiveDate,
}

#[derive(Default)]
struct State {
    access: Option<Access>,
    login_started: Option<Instant>,
    problem: Option<String>,
}

/// What the web app may know. The secret and session are never sent to it.
#[derive(Debug, Serialize)]
pub struct Status {
    pub app_code: Option<String>,
    pub client_id: Option<String>,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Segment {
    Stock,
    Index,
    Option,
}

impl Segment {
    fn code(self) -> &'static str {
        match self {
            Self::Stock => "NSE",
            // Missing from the main docs table, but shown in their index example.
            Self::Index => "NSE::index",
            Self::Option => "NFO",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ohlc {
    pub last: Paise,
    pub open: Paise,
    pub high: Paise,
    pub low: Paise,
    pub previous_close: Paise,
    pub average: Option<f64>,
    pub volume: i64,
    /// Time of the last update, as `HH:MM`.
    pub time: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Leg {
    pub token: String,
    pub name: String,
    pub last: Paise,
    pub previous_close: Paise,
    pub oi: i64,
    pub previous_oi: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Strike {
    pub strike: i64,
    pub ce: Leg,
    pub pe: Leg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderKind {
    StopLimit { trigger: Paise, limit: Paise },
    Limit,
    Other,
}

/// One line of the order book.
#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    id: String,
    pub token: String,
    pub is_sell: bool,
    pub is_open: bool,
    /// A stop order whose trigger price hasn't been reached.
    pub is_waiting: bool,
    pub quantity: i64,
    pub filled: i64,
    pub kind: OrderKind,
}

/// What to change an order to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewTerms {
    StopLimit { trigger: Paise, limit: Paise },
    Limit { price: Paise },
}

#[derive(Clone)]
pub struct AliceBlue {
    client: reqwest::Client,
    endpoints: Endpoints,
    file: Option<PathBuf>,
    gap: Duration,
    state: Arc<Mutex<State>>,
    last_request: Arc<tokio::sync::Mutex<Option<tokio::time::Instant>>>,
}

impl AliceBlue {
    /// With no file, nothing is kept after the app stops.
    pub fn new(endpoints: Endpoints, file: Option<PathBuf>) -> Result<Self, Box<dyn std::error::Error>> {
        let access = match file.as_ref().map(fs::read) {
            Some(Ok(bytes)) => Some(serde_json::from_slice(&bytes)?),
            Some(Err(e)) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => None,
        };
        Ok(Self {
            client: reqwest::Client::builder().timeout(TIMEOUT).user_agent("traders-helper/0.1").build()?,
            endpoints,
            gap: if file.is_some() { GAP } else { Duration::ZERO },
            file,
            state: Arc::new(Mutex::new(State { access, ..State::default() })),
            last_request: Arc::default(),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self, today: NaiveDate) -> Status {
        let state = self.state();
        let access = state.access.as_ref();
        Status {
            app_code: access.map(|a| a.app_code.clone()),
            client_id: access.and_then(|a| a.session.as_ref()).filter(|s| s.day == today).map(|s| s.client_id.clone()),
            problem: state.problem.clone(),
        }
    }

    /// True once an app code is saved. From then on, made-up sample prices are never shown.
    pub fn is_set_up(&self) -> bool {
        self.state().access.is_some()
    }

    fn token(&self, today: NaiveDate) -> Result<String, AppError> {
        let state = self.state();
        let session = state.access.as_ref().and_then(|a| a.session.as_ref()).filter(|s| s.day == today);
        session.map(|s| s.token.clone()).ok_or(AppError::LoginNeeded)
    }

    pub fn is_connected(&self, today: NaiveDate) -> bool {
        self.token(today).is_ok()
    }

    fn keep(&self, access: Option<Access>) -> Result<(), AppError> {
        if let Some(path) = &self.file {
            let written = match &access {
                Some(access) => write_private(path, &serde_json::to_vec(access).unwrap_or_default()),
                None => fs::remove_file(path).or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
            };
            written.map_err(|e| AppError::Internal(format!("can't save the Alice Blue login: {e}")))?;
        }
        *self.state() = State { access, ..State::default() };
        Ok(())
    }

    pub fn save_app(&self, app_code: &str, api_secret: &str) -> Result<(), AppError> {
        self.keep(Some(Access { app_code: app_code.into(), api_secret: api_secret.into(), session: None }))
    }

    pub fn forget(&self) -> Result<(), AppError> {
        self.keep(None)
    }

    /// The page where the trader types their password. This app never sees it.
    pub fn login_page(&self) -> Result<String, AppError> {
        let mut state = self.state();
        let code = state.access.as_ref().map(|a| a.app_code.clone());
        let code = code.ok_or(AppError::BadRequest("Save your app code and API secret first."))?;
        let url = Url::parse_with_params(&self.endpoints.login, [("appcode", code)]);
        state.login_started = Some(Instant::now());
        url.map(String::from).map_err(|e| AppError::Internal(e.to_string()))
    }

    /// Finishes a login that this app started. The reason for a failure is kept for the Settings screen.
    pub async fn finish_login(&self, user_id: &str, auth_code: &str, today: NaiveDate) {
        let result = self.exchange(user_id, auth_code, today).await;
        if let Err(error) = result {
            tracing::warn!(%error, "Alice Blue login failed");
            self.state().problem = Some(error.to_string());
        } else {
            tracing::info!("logged in to Alice Blue");
        }
    }

    async fn exchange(&self, user_id: &str, auth_code: &str, today: NaiveDate) -> Result<(), AppError> {
        let access = {
            let mut state = self.state();
            // Another website could send the browser here, so only a login begun in this app counts.
            let started = state.login_started.take().is_some_and(|at| at.elapsed() < LOGIN_WINDOW);
            state.access.clone().filter(|_| started)
        };
        let access = access.ok_or(AppError::BadRequest("Start the login again from this page."))?;
        let digest = Sha256::digest(format!("{user_id}{auth_code}{}", access.api_secret));
        let checksum: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        let request = self
            .client
            .post(format!("{}/open-api/od/v1/vendor/getUserDetails", self.endpoints.api))
            .json(&json!({ "checkSum": checksum }));
        let reply = self.send(request).await?;
        let text = |key: &str| reply.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        let session = Session { token: text("userSession"), client_id: text("clientId"), day: today };
        if session.token.is_empty() {
            return Err(AppError::Upstream("Alice Blue accepted the login but sent no session.".into()));
        }
        self.keep(Some(Access { session: Some(session), ..access }))
    }

    /// Sends one request at a time, spaced out, and turns Alice Blue's error replies into errors.
    async fn send(&self, request: RequestBuilder) -> Result<Value, AppError> {
        {
            let mut last = self.last_request.lock().await;
            if let Some(at) = *last {
                tokio::time::sleep_until(at + self.gap).await;
            }
            *last = Some(tokio::time::Instant::now());
        }
        let unreachable = |e: reqwest::Error| {
            tracing::warn!(error = %e, "Alice Blue request failed");
            AppError::Upstream("Can't reach Alice Blue. Check your internet connection.".into())
        };
        let response = request.send().await.map_err(unreachable)?;
        let status = response.status();
        let body: Value = serde_json::from_str(&response.text().await.map_err(unreachable)?).unwrap_or_default();
        let field = |names: [&str; 2]| names.iter().find_map(|n| body.get(n).and_then(Value::as_str)).unwrap_or_default();
        if status.is_success() && field(["stat", "status"]).eq_ignore_ascii_case("ok") {
            return Ok(body);
        }
        let message: String = field(["emsg", "message"]).chars().take(200).collect();
        let lower = message.to_lowercase();
        // One chart error mentions both market time and an expired session, so it proves neither.
        if status == StatusCode::UNAUTHORIZED || (lower.contains("session expired") && !lower.contains("market time")) {
            if let Some(access) = &mut self.state().access {
                access.session = None;
            }
            return Err(AppError::LoginNeeded);
        }
        if lower.contains("no data") {
            return Ok(Value::Null);
        }
        tracing::warn!(%status, message, "Alice Blue refused a request");
        Err(AppError::Upstream(if message.is_empty() {
            format!("Alice Blue answered with error {}.", status.as_u16())
        } else {
            format!("Alice Blue said: {message}")
        }))
    }

    async fn post(&self, path: &str, body: Value, today: NaiveDate) -> Result<Value, AppError> {
        let url = format!("{}{path}", self.endpoints.api);
        self.send(self.client.post(url).bearer_auth(self.token(today)?).json(&body)).await
    }

    async fn get(&self, path: &str, today: NaiveDate) -> Result<Value, AppError> {
        let url = format!("{}{path}", self.endpoints.api);
        self.send(self.client.get(url).bearer_auth(self.token(today)?)).await
    }

    /// Today's NIFTY option orders.
    pub async fn orders(&self, today: NaiveDate) -> Result<Vec<Order>, AppError> {
        let reply = self.get("/open-api/od/v1/orders/book", today).await?;
        rows(&reply).filter(|row| is_nifty(row)).map(order).collect::<Option<_>>().ok_or_else(|| {
            // Skipping an unreadable order could hide a second exit order.
            AppError::Upstream("Alice Blue's order book has changed format, so the app isn't touching any order.".into())
        })
    }

    /// Units of one NIFTY option held now, after buys and sells.
    pub async fn net_quantity(&self, token: &str, today: NaiveDate) -> Result<Option<i64>, AppError> {
        let reply = self.get("/open-api/od/v1/positions", today).await?;
        let held = rows(&reply).filter(|row| is_nifty(row) && label(row, "instrumentId").as_deref() == Some(token));
        Ok(held.map(|row| number(row, "netQuantity").map(|n| n as i64)).sum::<Option<i64>>())
    }

    /// Changes an order that is already at Alice Blue. This app has no call that places a new one.
    pub async fn modify_order(&self, order: &Order, terms: NewTerms, today: NaiveDate) -> Result<(), AppError> {
        let text = |p: Paise| format!("{}.{:02}", p / 100, p % 100);
        let (kind, trigger, price) = match terms {
            NewTerms::StopLimit { trigger, limit } => ("SL", text(trigger), text(limit)),
            NewTerms::Limit { price } => ("LIMIT", String::new(), text(price)),
        };
        let body = json!({
            "brokerOrderId": order.id, "quantity": order.quantity, "orderType": kind, "slTriggerPrice": trigger,
            "price": price, "slLegPrice": "", "trailingSlAmount": "", "targetLegPrice": "", "validity": "DAY",
            "disclosedQuantity": "0", "marketProtectionPercent": "", "deviceId": "",
        });
        self.post("/open-api/od/v1/orders/modify", body, today).await.map(drop)
    }

    async fn contract_file(&self, name: &str) -> Result<String, AppError> {
        let failed = |e: reqwest::Error| {
            tracing::warn!(error = %e, name, "contract file failed");
            AppError::Upstream("Can't download Alice Blue's list of contracts.".into())
        };
        let url = format!("{}/{name}", self.endpoints.contracts);
        let request = self.client.get(url).timeout(Duration::from_secs(90));
        let response = request.send().await.and_then(reqwest::Response::error_for_status).map_err(failed)?;
        response.text().await.map_err(failed)
    }

    /// Alice Blue's number for each NSE share, by symbol.
    pub async fn stock_tokens(&self) -> Result<HashMap<String, String>, AppError> {
        let file = self.contract_file("NSE.csv").await?;
        let rows = csv(&file, ["Symbol", "Token", "Group Name"]);
        let tokens: HashMap<_, _> =
            rows.filter(|[_, _, group]| group == "EQ").map(|[symbol, token, _]| (symbol, whole(&token))).collect();
        if tokens.is_empty() {
            return Err(AppError::Upstream("Alice Blue's list of shares has changed format.".into()));
        }
        Ok(tokens)
    }

    /// The current NIFTY lot size.
    pub async fn nifty_lot_size(&self) -> Result<Option<i64>, AppError> {
        let file = self.contract_file("NFO.csv").await?;
        let mut rows = csv(&file, ["Symbol", "Lot Size", "Option Type"]);
        Ok(rows.find(|[symbol, _, kind]| symbol == "NIFTY" && kind == "CE").and_then(|[_, lot, _]| whole(&lot).parse().ok()))
    }

    pub async fn quotes(
        &self,
        tokens: &[(Segment, &str)],
        today: NaiveDate,
    ) -> Result<HashMap<String, Ohlc>, AppError> {
        let wanted: Vec<Value> = tokens.iter().map(|(segment, t)| json!({ "exchange": segment.code(), "token": t })).collect();
        let reply = self.post("/open-api/od/ChartAPIService/chart/get/multi/ohlc", Value::Array(wanted), today).await?;
        Ok(rows(&reply)
            .filter_map(|row| {
                let ohlc = Ohlc {
                    last: paise(row, "ltp")?,
                    open: paise(row, "open")?,
                    high: paise(row, "high")?,
                    low: paise(row, "low")?,
                    previous_close: paise(row, "close")?,
                    average: number(row, "avg").filter(|a| *a > 0.0).map(|a| a * 100.0),
                    volume: number(row, "volume").unwrap_or_default() as i64,
                    time: row.get("ft").and_then(Value::as_str).unwrap_or_default().to_owned(),
                };
                Some((label(row, "tk")?, ohlc))
            })
            .collect())
    }

    /// One-minute candles that started from `from` up to `to`, oldest first.
    pub async fn minutes(
        &self,
        segment: Segment,
        token: &str,
        from: NaiveDateTime,
        to: NaiveDateTime,
    ) -> Result<Vec<Candle>, AppError> {
        self.history(segment, token, "1", unix_ms(from), unix_ms(to), to.date()).await
    }

    /// Daily candles for the past year.
    pub async fn days(&self, segment: Segment, token: &str, today: NaiveDate) -> Result<Vec<Candle>, AppError> {
        // Daily requests need midnight UTC boundaries, or they come back empty.
        let midnight = |day: NaiveDate| day.and_time(chrono::NaiveTime::MIN).and_utc().timestamp_millis();
        let (from, to) = (midnight(today - Days::new(366)), midnight(today + Days::new(1)));
        self.history(segment, token, "D", from, to, today).await
    }

    async fn history(
        &self,
        segment: Segment,
        token: &str,
        resolution: &str,
        from: i64,
        to: i64,
        today: NaiveDate,
    ) -> Result<Vec<Candle>, AppError> {
        let body = json!({
            "token": token, "exchange": segment.code(), "resolution": resolution,
            "from": from.to_string(), "to": to.to_string(),
        });
        let reply = self.post("/open-api/od/ChartAPIService/api/chart/history", body, today).await?;
        let mut candles: Vec<Candle> = rows(&reply).filter_map(candle).collect();
        candles.sort_by_key(|c| c.time);
        candles.dedup_by_key(|c| c.time);
        Ok(candles)
    }

    /// NIFTY expiries that can still be traded, nearest first, with the text Alice Blue uses for each.
    pub async fn expiries(&self, today: NaiveDate) -> Result<Vec<(NaiveDate, String)>, AppError> {
        let body = json!({ "underlying": "NIFTY", "exch": "nse_fo" });
        let reply = self.post("/obrest/optionChain/getUnderlyingExp", body, today).await?;
        let mut dates: Vec<_> = rows(&reply)
            .filter_map(|r| r.get("underlying_expiry")?.as_array())
            .flatten()
            .filter_map(Value::as_str)
            .filter_map(|text| Some((NaiveDate::parse_from_str(text, "%d%b%y").ok()?, text.to_owned())))
            .filter(|(day, _)| *day >= today)
            .collect();
        dates.sort();
        Ok(dates)
    }

    pub async fn option_chain(&self, expiry: &str, today: NaiveDate) -> Result<Vec<Strike>, AppError> {
        // The docs call this the strike interval but allow only 5 to 25, so it's the number of strikes.
        let body = json!({ "underlying": "NIFTY", "expiry": expiry, "interval": 25, "exch": "nse_fo" });
        let reply = self.post("/obrest/optionChain/getOptionChain", body, today).await?;
        let mut strikes: Vec<Strike> = rows(&reply)
            .filter_map(|r| r.get("data")?.as_array())
            .flatten()
            .filter_map(|pair| {
                let (ce, pe) = (leg(pair.get("CE")?)?, leg(pair.get("PE")?)?);
                Some(Strike { strike: strike_of(&ce.name)?, ce, pe })
            })
            .collect();
        strikes.sort_by_key(|s| s.strike);
        strikes.dedup_by_key(|s| s.strike);
        Ok(strikes)
    }
}

#[cfg(unix)]
fn write_private(path: &PathBuf, bytes: &[u8]) -> io::Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    // Written beside the old file and swapped in, so a crash can't leave half a file.
    let draft = path.with_extension("tmp");
    let _ = fs::remove_file(&draft);
    fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&draft)?.write_all(bytes)?;
    fs::rename(draft, path)
}

#[cfg(not(unix))]
fn write_private(path: &PathBuf, bytes: &[u8]) -> io::Result<()> {
    let draft = path.with_extension("tmp");
    fs::write(&draft, bytes)?;
    fs::rename(draft, path)
}

fn unix_ms(ist: NaiveDateTime) -> i64 {
    (ist - chrono::Duration::minutes(330)).and_utc().timestamp_millis()
}

fn rows(reply: &Value) -> impl Iterator<Item = &Value> {
    reply.get("result").and_then(Value::as_array).into_iter().flatten()
}

/// Alice Blue sends some numbers as text.
pub fn number(row: &Value, key: &str) -> Option<f64> {
    match row.get(key)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
    .filter(|n: &f64| n.is_finite())
}

pub fn paise(row: &Value, key: &str) -> Option<Paise> {
    number(row, key).map(|n| (n * 100.0).round() as Paise)
}

fn label(row: &Value, key: &str) -> Option<String> {
    match row.get(key)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Some contract files write whole numbers as `3045.0`.
fn whole(text: &str) -> String {
    text.trim_end_matches(".0").to_owned()
}

fn candle(row: &Value) -> Option<Candle> {
    let time = NaiveDateTime::parse_from_str(row.get("time")?.as_str()?, "%Y-%m-%d %H:%M:%S").ok()?;
    let candle = Candle {
        // One-minute candles are stamped at second 59 of the minute they cover.
        time: time.date().and_hms_opt(chrono::Timelike::hour(&time), chrono::Timelike::minute(&time), 0)?,
        open: paise(row, "open")?,
        high: paise(row, "high")?,
        low: paise(row, "low")?,
        close: paise(row, "close")?,
        volume: number(row, "volume").unwrap_or_default() as i64,
    };
    let sane = candle.low > 0 && candle.low <= candle.open.min(candle.close) && candle.high >= candle.open.max(candle.close);
    sane.then_some(candle)
}

/// Share and option numbers can overlap, so the name has to match as well.
fn is_nifty(row: &Value) -> bool {
    row.get("tradingSymbol").and_then(Value::as_str).is_some_and(|name| name.starts_with("NIFTY"))
}

fn order(row: &Value) -> Option<Order> {
    let word = |key: &str| Some(row.get(key)?.as_str()?.trim().to_uppercase());
    let ended = ["COMPLETE", "COMPLETED", "REJECTED", "CANCELLED", "CANCELED", "EXPIRED"];
    Some(Order {
        id: label(row, "brokerOrderId")?,
        token: label(row, "instrumentId")?,
        is_sell: match word("transactionType")?.as_str() {
            "SELL" | "S" => true,
            "BUY" | "B" => false,
            _ => return None,
        },
        is_open: !ended.contains(&word("orderStatus")?.as_str()),
        is_waiting: word("orderStatus")?.contains("TRIGGER") && !word("orderStatus")?.contains("TRIGGERED"),
        quantity: number(row, "quantity")? as i64,
        filled: number(row, "filledQuantity")? as i64,
        kind: match word("orderType")?.as_str() {
            "SL" => OrderKind::StopLimit { trigger: paise(row, "slTriggerPrice")?, limit: paise(row, "price")? },
            "LIMIT" | "L" => OrderKind::Limit,
            _ => OrderKind::Other,
        },
    })
}

fn leg(row: &Value) -> Option<Leg> {
    Some(Leg {
        token: label(row, "token")?,
        name: row.get("tradingsymbol")?.as_str()?.to_owned(),
        last: paise(row, "ltp")?,
        previous_close: paise(row, "pdc").unwrap_or_default(),
        oi: number(row, "oi").unwrap_or_default() as i64,
        previous_oi: number(row, "pdoi").unwrap_or_default() as i64,
    })
}

/// `NIFTY25AUG26C23600` is the 23600 call.
fn strike_of(name: &str) -> Option<i64> {
    name.rsplit(['C', 'P']).next()?.parse().ok()
}

/// Picks columns by name. These files have no quoted fields.
fn csv<const N: usize>(text: &str, names: [&str; N]) -> impl Iterator<Item = [String; N]> {
    let mut lines = text.lines();
    let header: Vec<&str> = lines.next().unwrap_or_default().split(',').map(str::trim).collect();
    let columns = names.map(|name| header.iter().position(|h| h.eq_ignore_ascii_case(name)));
    lines.filter_map(move |line| {
        let cells: Vec<&str> = line.split(',').map(str::trim).collect();
        let picked: Vec<String> = columns.iter().map_while(|c| Some((*cells.get((*c)?)?).to_owned())).collect();
        picked.try_into().ok()
    })
}
