use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use chrono::NaiveDateTime;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use server::{App, Store, router};
use tower::ServiceExt;

/// Monday 28 December 2026, 11:30 IST.
fn clock() -> NaiveDateTime {
    "2026-12-28T11:30:00".parse().unwrap()
}

fn app() -> Router {
    router(App::new(Store::in_memory().unwrap(), clock), None)
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn call(app: &Router, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "localhost:8787")
        .header("content-type", "application/json")
        .body(if body.is_null() { Body::empty() } else { Body::from(body.to_string()) })
        .unwrap();
    send(app, request).await
}

fn id(n: u8) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

fn trade(n: u8, entry: &str, exit: Option<(&str, i64)>) -> Value {
    json!({
        "id": id(n), "mode": "live", "setup": "pullback", "side": "CE", "strike": 26000,
        "expiry": "2027-01-05", "moneyness": "atm", "lots": 1, "lot_size": 65,
        "entry_at": format!("2026-12-28T{entry}:00"), "entry_premium": 15000, "stop_premium": 13600,
        "target_premium": null, "index_entry": 2600000, "index_stop": 2597200, "index_target": 2605600,
        "rules": [true, true, true, true, true], "reason": "Pullback to EMA 21",
        "exit_at": exit.map(|(t, _)| format!("2026-12-28T{t}:00")), "exit_premium": exit.map(|(_, p)| p),
        "exit_reason": exit.map(|_| "manual"), "charges": exit.map(|_| 6500), "notes": ""
    })
}

#[tokio::test]
async fn a_day_with_two_buys_is_over() {
    let app = app();
    let (status, first) = call(&app, "POST", "/api/trades", trade(1, "10:00", Some(("10:20", 16000)))).await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    assert_eq!((first["net"].as_i64(), first["breaks"].clone()), (Some(58_500), json!([])));

    let (_, before) = call(&app, "GET", "/api/dashboard", Value::Null).await;
    assert_eq!(before["day"]["blocks"], json!([]));

    call(&app, "POST", "/api/trades", trade(2, "11:00", None)).await;
    let (_, during) = call(&app, "GET", "/api/dashboard", Value::Null).await;
    assert_eq!(during["day"]["blocks"], json!(["max_buys", "open_trade"]));
    assert_eq!(during["open_trades"][0]["id"], id(2));

    let mut close = trade(2, "11:00", Some(("11:20", 14000)));
    close["version"] = json!(1);
    let (status, _) = call(&app, "PUT", &format!("/api/trades/{}", id(2)), close.clone()).await;
    assert_eq!(status, StatusCode::OK);
    let (_, after) = call(&app, "GET", "/api/dashboard", Value::Null).await;
    assert_eq!(after["day"]["blocks"], json!(["max_buys"]));
    assert_eq!(after["day"]["day_net"], 58_500 - 71_500);
    assert_eq!(after["trial"]["closed"], 2);

    // The same edit again is based on an old copy.
    let (status, _) = call(&app, "PUT", &format!("/api/trades/{}", id(2)), close).await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn saving_twice_stores_one_trade() {
    let app = app();
    assert_eq!(call(&app, "POST", "/api/trades", trade(1, "10:00", None)).await.0, StatusCode::CREATED);
    assert_eq!(call(&app, "POST", "/api/trades", trade(1, "10:00", None)).await.0, StatusCode::OK);
    let (_, trades) = call(&app, "GET", "/api/trades", Value::Null).await;
    assert_eq!(trades.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn invalid_trades_name_the_field() {
    let mut bad = trade(1, "10:00", None);
    bad["stop_premium"] = json!(16000);
    let (status, body) = call(&app(), "POST", "/api/trades", bad).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["fields"][0]["field"], "stop_premium");
}

#[tokio::test]
async fn a_voided_trade_stays_visible_but_stops_counting() {
    let app = app();
    call(&app, "POST", "/api/trades", trade(1, "10:00", Some(("10:20", 10000)))).await;
    let path = format!("/api/trades/{}/void", id(1));
    assert_eq!(call(&app, "POST", &path, json!({"version": 1, "reason": " "})).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&app, "POST", &path, json!({"version": 1, "reason": "Wrong day"})).await.0, StatusCode::NO_CONTENT);
    let (_, trades) = call(&app, "GET", "/api/trades", Value::Null).await;
    assert_eq!(trades[0]["void_reason"], "Wrong day");
    let (_, dashboard) = call(&app, "GET", "/api/dashboard", Value::Null).await;
    assert_eq!((dashboard["day"]["buys"].as_i64(), dashboard["account"]["equity"].as_i64()), (Some(0), Some(1_00_000_00)));
}

#[tokio::test]
async fn one_r_is_kept_when_the_risk_setting_changes() {
    let app = app();
    call(&app, "POST", "/api/trades", trade(1, "10:00", Some(("10:20", 16000)))).await;
    let (_, mut settings) = call(&app, "GET", "/api/settings", Value::Null).await;
    settings["values"]["max_risk"] = json!(200_000);
    assert_eq!(call(&app, "PUT", "/api/settings", settings).await.0, StatusCode::OK);
    let (_, trades) = call(&app, "GET", "/api/trades", Value::Null).await;
    assert_eq!(trades[0]["one_r"], 100_000);
}

#[tokio::test]
async fn deposits_raise_equity() {
    let app = app();
    let flow = |date: &str| json!({"id": id(9), "date": date, "amount": 700_000, "note": "Monthly"});
    assert_eq!(call(&app, "POST", "/api/cash-flows", flow("2025-12-31")).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(call(&app, "POST", "/api/cash-flows", flow("2026-12-28")).await.0, StatusCode::CREATED);
    let (_, dashboard) = call(&app, "GET", "/api/dashboard", Value::Null).await;
    assert_eq!(dashboard["account"]["equity"], 1_07_000_00);
}

#[tokio::test]
async fn screenshots_must_be_images() {
    let app = app();
    call(&app, "POST", "/api/trades", trade(1, "10:00", None)).await;
    let upload = |bytes: &'static [u8]| {
        Request::put(format!("/api/trades/{}/screenshot", id(1)))
            .header("host", "127.0.0.1:8787")
            .body(Body::from(bytes))
            .unwrap()
    };
    assert_eq!(send(&app, upload(b"<script>alert(1)</script>")).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(send(&app, upload(b"\x89PNG\r\n\x1a\nrest")).await.0, StatusCode::NO_CONTENT);
    let (_, trades) = call(&app, "GET", "/api/trades", Value::Null).await;
    assert_eq!(trades[0]["has_screenshot"], true);
}

#[tokio::test]
async fn other_websites_are_refused() {
    let app = app();
    for (host, origin, expected) in [
        ("localhost:8787", None, StatusCode::OK),
        ("localhost:8787", Some("http://localhost:5173"), StatusCode::OK),
        ("localhost:8787", Some("https://evil.example"), StatusCode::FORBIDDEN),
        ("localhost:8787", Some("http://localhost.evil.example"), StatusCode::FORBIDDEN),
        ("localhost:8787", Some("null"), StatusCode::FORBIDDEN),
        ("evil.example:8787", None, StatusCode::FORBIDDEN),
    ] {
        let mut request = Request::get("/api/trades").header("host", host);
        if let Some(origin) = origin {
            request = request.header("origin", origin);
        }
        let (status, _) = send(&app, request.body(Body::empty()).unwrap()).await;
        assert_eq!(status, expected, "{host} {origin:?}");
    }
}
