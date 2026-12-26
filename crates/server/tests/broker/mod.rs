//! A stand-in for Alice Blue, shaped like the examples in its documentation. Prices are made up.

use axum::{
    Json, Router,
    extract::State,
    http::HeaderMap,
    routing::{get, post},
};
use chrono::{DateTime, Datelike, Duration, NaiveDateTime, Timelike, Weekday};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};

pub const SESSION: &str = "SESSION-TOKEN";
pub const VOLUME: i64 = 1000;

/// The orders, position and option price that a test can change while the app is running.
#[derive(Default)]
pub struct Desk {
    pub orders: Vec<Value>,
    pub held: i64,
    /// 0 leaves the usual made-up quote.
    pub premium: f64,
    /// When that price was traded.
    pub time: String,
    /// Every request to change an order.
    pub changes: Vec<Value>,
    /// Says yes to changes without making them.
    pub ignores_changes: bool,
}

pub type SharedDesk = Arc<Mutex<Desk>>;

/// A stop order for one lot of the 26000 call.
#[allow(dead_code, reason = "the example has no orders")]
pub fn stop_order(trigger: &str, limit: &str) -> Value {
    json!({
        "brokerOrderId": "ORDER1", "exchange": "NFO", "tradingSymbol": "NIFTY05JAN27C26000", "instrumentId": "26000C",
        "transactionType": "SELL", "quantity": 65, "filledQuantity": 0, "pendingQuantity": 65, "product": "INTRADAY",
        "orderType": "SL", "price": limit, "slTriggerPrice": trigger, "orderStatus": "trigger pending"
    })
}

async fn order_book(State(desk): State<SharedDesk>, headers: HeaderMap) -> Json<Value> {
    if !allowed(&headers) {
        return not_ok("Session Expired");
    }
    Json(json!({ "status": "Ok", "message": "Success", "result": desk.lock().unwrap().orders }))
}

async fn positions(State(desk): State<SharedDesk>) -> Json<Value> {
    let held = desk.lock().unwrap().held;
    let row = json!({ "instrumentId": "26000C", "tradingSymbol": "NIFTY05JAN27C26000", "netQuantity": held });
    Json(json!({ "status": "Ok", "message": "Success", "result": [row] }))
}

async fn modify(State(desk): State<SharedDesk>, Json(body): Json<Value>) -> Json<Value> {
    let mut desk = desk.lock().unwrap();
    desk.changes.push(body.clone());
    if !desk.ignores_changes {
        let order = desk.orders.iter_mut().find(|o| o["brokerOrderId"] == body["brokerOrderId"]).unwrap();
        for key in ["orderType", "slTriggerPrice", "price"] {
            order[key] = body[key].clone();
        }
    }
    Json(json!({ "status": "Ok", "message": "Success", "result": [{ "brokerOrderId": body["brokerOrderId"] }] }))
}

fn not_ok(message: &str) -> Json<Value> {
    Json(json!({ "stat": "Not_ok", "emsg": message }))
}

fn allowed(headers: &HeaderMap) -> bool {
    headers.get("authorization").is_some_and(|h| h == format!("Bearer {SESSION}").as_str())
}

async fn user_details(Json(body): Json<Value>) -> Json<Value> {
    let expected: String = Sha256::digest("AB1234AUTH1SECRET1").iter().map(|b| format!("{b:02x}")).collect();
    if body["checkSum"] == expected.as_str() {
        Json(json!({ "stat": "Ok", "clientId": "AB1234", "userSession": SESSION }))
    } else {
        not_ok("Invalid auth code")
    }
}

async fn ohlc(State(desk): State<SharedDesk>, headers: HeaderMap, Json(body): Json<Value>) -> Json<Value> {
    if !allowed(&headers) {
        return not_ok("Session Expired");
    }
    let premium = desk.lock().unwrap().premium;
    if premium > 0.0 && body[0]["exchange"] == "NFO" {
        let row = json!({
            "tk": body[0]["token"], "ltp": premium, "open": premium, "high": premium, "low": premium, "close": premium,
            "volume": 1, "ft": desk.lock().unwrap().time
        });
        return Json(json!({ "status": "Ok", "message": "Success", "reason": null, "result": [row] }));
    }
    let scale = |r: &Value| if r["exchange"] == "NSE::index" { 20.0 } else { 1.0 };
    let rows: Vec<Value> = body.as_array().unwrap().iter().map(|r| json!({
        "e": r["exchange"], "tk": r["token"], "ltp": 1234.5 * scale(r), "open": 1220.0 * scale(r),
        "high": 1240.0 * scale(r), "low": 1215.05 * scale(r), "close": 1210.0 * scale(r), "avg": "1230.00", "volume": 500000, "oi": 0, "poi": 0, "ft": "11:29"
    })).collect();
    Json(json!({ "status": "Ok", "message": "Success", "reason": null, "result": rows }))
}

fn ist(ms: &Value) -> NaiveDateTime {
    let ms: i64 = ms.as_str().unwrap().parse().unwrap();
    DateTime::from_timestamp_millis(ms).unwrap().naive_utc() + Duration::minutes(330)
}

/// A slow wave, so that trends, pullbacks and swings all appear.
fn price(at: NaiveDateTime, base: f64) -> f64 {
    let minutes = at.and_utc().timestamp() as f64 / 60.0;
    base * (1.0 + 0.004 * (minutes / 97.0).sin() + 0.0012 * (minutes / 13.0).sin())
}

async fn history(headers: HeaderMap, Json(body): Json<Value>) -> Json<Value> {
    if !allowed(&headers) {
        return not_ok("Session Expired");
    }
    let (from, to) = (ist(&body["from"]), ist(&body["to"]));
    let index = body["exchange"] == "NSE::index";
    let base = if index { 26000.0 } else { 1230.0 };
    let volume = if index { 0 } else { VOLUME };
    let mut rows = Vec::new();
    let mut add = |at: NaiveDateTime, step: Duration, stamp: Duration| {
        let (open, close) = (price(at, base), price(at + step, base));
        rows.push(json!({
            "open": open, "high": open.max(close) + 1.0, "low": open.min(close) - 1.0, "close": close,
            "volume": volume, "time": (at + stamp).format("%Y-%m-%d %H:%M:%S").to_string()
        }));
    };
    let mut at = from.with_second(0).unwrap().with_nanosecond(0).unwrap();
    while at <= to {
        let weekend = matches!(at.weekday(), Weekday::Sat | Weekday::Sun);
        let minute = at.hour() * 60 + at.minute();
        if body["resolution"] == "D" {
            if !weekend {
                add(at.date().and_hms_opt(0, 0, 0).unwrap(), Duration::hours(6), Duration::zero());
            }
            at += Duration::days(1);
        } else {
            if !weekend && (555..930).contains(&minute) {
                add(at, Duration::minutes(1), Duration::seconds(59));
            }
            at += Duration::minutes(1);
        }
    }
    if rows.is_empty() { not_ok("No data available") } else { Json(json!({ "stat": "Ok", "result": rows })) }
}

async fn expiries() -> Json<Value> {
    let list = json!([{ "underlying": "NIFTY", "underlying_expiry": ["05JAN27", "29DEC26", "22DEC26"] }]);
    Json(json!({ "status": "Ok", "message": "Success", "result": list }))
}

async fn chain(Json(body): Json<Value>) -> Json<Value> {
    let leg = |strike: i64, side: &str| {
        let inside = (if side == "C" { 26000 - strike } else { strike - 26000 }) as f64;
        let premium = inside.max(0.0) + 130.0 * (-(inside / 300.0).powi(2)).exp();
        json!({
            "forInsName": "", "gval": "0", "ltp": format!("{premium:.2}"), "oi": "256295.0", "pdc": "120.0",
            "pdoi": "239980", "token": format!("{strike}{side}"),
            "tradingsymbol": format!("NIFTY{}{side}{strike}", body["expiry"].as_str().unwrap())
        })
    };
    let data: Vec<Value> =
        (25500..=26500).step_by(50).map(|k| json!({ "CE": leg(k, "C"), "PE": leg(k, "P") })).collect();
    Json(json!({ "status": "Ok", "message": "Success", "result": [{ "data": data }] }))
}

async fn shares() -> String {
    let symbols = "ADANIENT ADANIPORTS APOLLOHOSP ASIANPAINT AXISBANK BAJAJ-AUTO BAJAJFINSV BAJFINANCE BEL BHARTIARTL BSE \
        CIPLA COALINDIA DRREDDY EICHERMOT ETERNAL GRASIM HCLTECH HDFCBANK HDFCLIFE HINDALCO HINDUNILVR ICICIBANK INDIGO \
        INFY ITC JIOFIN JSWSTEEL KOTAKBANK LT M&M MARUTI MAXHEALTH NESTLEIND NTPC ONGC POWERGRID RELIANCE SBILIFE SBIN \
        SHRIRAMFIN SUNPHARMA TATACONSUM TATASTEEL TCS TECHM TITAN TMPV TRENT ULTRACEMCO FEDERALBNK INDUSINDBK IDFCFIRSTB \
        AUBANK BANKBARODA";
    let rows = symbols.split_whitespace().enumerate();
    let lines: Vec<String> = rows.map(|(i, s)| format!("NSE,{s},{s}-EQ,EQ,{}.0", 1000 + i)).collect();
    format!("Exch,Symbol,Trading Symbol,Group Name,Token\n{}\n", lines.join("\n"))
}

async fn derivatives() -> &'static str {
    "Exch,Symbol,Option Type,Lot Size,Token\nNFO,BANKNIFTY,CE,30,1\nNFO,NIFTY,XX,65,2\nNFO,NIFTY,CE,65,3\n"
}

pub fn routes(desk: SharedDesk) -> Router {
    Router::new()
        .route("/open-api/od/v1/vendor/getUserDetails", post(user_details))
        .route("/open-api/od/ChartAPIService/chart/get/multi/ohlc", post(ohlc))
        .route("/open-api/od/ChartAPIService/api/chart/history", post(history))
        .route("/obrest/optionChain/getUnderlyingExp", post(expiries))
        .route("/obrest/optionChain/getOptionChain", post(chain))
        .route("/open-api/od/v1/orders/book", get(order_book))
        .route("/open-api/od/v1/orders/modify", post(modify))
        .route("/open-api/od/v1/positions", get(positions))
        .route("/contracts/NSE.csv", get(shares))
        .route("/contracts/NFO.csv", get(derivatives))
        .with_state(desk)
}

#[allow(dead_code, reason = "the example serves the routes itself")]
pub async fn start() -> String {
    start_with(SharedDesk::default()).await
}

#[allow(dead_code, reason = "the example serves the routes itself")]
pub async fn start_with(desk: SharedDesk) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, routes(desk)).await });
    format!("http://{address}")
}
