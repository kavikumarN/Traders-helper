use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use chrono::NaiveDateTime;
use http_body_util::BodyExt;
use postgres::{Client, NoTls};
use serde_json::{Value, json};
use server::{AliceBlue, App, Endpoints, NewsFeed, Store, round, router, tick};
use std::sync::atomic::{AtomicU32, Ordering};
use tower::ServiceExt;

/// Monday 28 December 2026, 11:30 IST.
fn clock() -> NaiveDateTime {
    "2026-12-28T11:30:00".parse().unwrap()
}

fn app() -> Router {
    // Nothing listens here, so a test can't reach the real news service by mistake.
    app_with_news("http://127.0.0.1:1")
}

fn app_with_news(url: &str) -> Router {
    router(build(url, "http://127.0.0.1:1", clock), None, None)
}

fn build(news: &str, alice: &str, clock: fn() -> NaiveDateTime) -> App {
    build_on(new_database(), news, alice, clock)
}

fn build_on(database: String, news: &str, alice: &str, clock: fn() -> NaiveDateTime) -> App {
    let news = NewsFeed::new(news, std::time::Duration::ZERO).unwrap();
    let at = |path: &str| format!("{alice}{path}");
    let endpoints = Endpoints { api: at(""), login: at("/login"), contracts: at("/contracts") };
    App::new(open(database), news, AliceBlue::new(endpoints, None).unwrap(), clock)
}

fn test_server() -> String {
    std::env::var("TEST_DATABASE").unwrap_or("host=127.0.0.1 port=5433 user=postgres".into())
}

/// Connecting blocks, which isn't allowed on an async test's thread.
fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::spawn(work).join().unwrap()
}

/// The address of a new set of tables, so tests can share one Postgres server and run together.
fn new_database() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let name = format!("test_{}_{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
    let url = format!("{} application_name={name} options='-c search_path={name}'", test_server());
    blocking(move || {
        let mut admin = Client::connect(&test_server(), NoTls).expect("start the test database, as the README says");
        admin.batch_execute(&format!("CREATE SCHEMA {name}")).unwrap();
    });
    url
}

fn open(url: String) -> Store {
    blocking(move || Store::open(&url).unwrap())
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
    // On a server, one private address works too, but only over HTTPS and only for its own pages.
    let served = router(build("http://127.0.0.1:1", "http://127.0.0.1:1", clock), None, Some("app.example.ts.net".into()));
    for (host, origin, expected) in [
        ("app.example.ts.net", None, StatusCode::OK),
        ("app.example.ts.net", Some("https://app.example.ts.net"), StatusCode::OK),
        ("app.example.ts.net", Some("http://app.example.ts.net"), StatusCode::FORBIDDEN),
        ("app.example.ts.net", Some("http://localhost:8787"), StatusCode::FORBIDDEN),
        ("app.example.ts.net", Some("https://other.example.ts.net"), StatusCode::FORBIDDEN),
        ("app.example.ts.net.evil.example", None, StatusCode::FORBIDDEN),
        ("203.0.113.7", None, StatusCode::FORBIDDEN),
        ("localhost:8787", Some("https://app.example.ts.net"), StatusCode::FORBIDDEN),
        ("localhost:8787", None, StatusCode::OK),
    ] {
        let mut request = Request::get("/api/trades").header("host", host);
        if let Some(origin) = origin {
            request = request.header("origin", origin);
        }
        assert_eq!(send(&served, request.body(Body::empty()).unwrap()).await.0, expected, "{host} {origin:?}");
    }
    // A link on another website can open the app, but can't start a login or any other API call.
    let from_elsewhere = |path: &str| {
        let request = Request::get(path).header("host", "localhost:8787").header("sec-fetch-site", "cross-site");
        request.body(Body::empty()).unwrap()
    };
    assert_eq!(send(&app, from_elsewhere("/api/alice-blue/login")).await.0, StatusCode::FORBIDDEN);
    let back = "/api/alice-blue/callback?authCode=A&userId=B";
    assert_eq!(send(&app, from_elsewhere(back)).await.0, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn sample_prices_are_labelled_and_agree_with_the_chart() {
    let app = app();
    let (_, list) = call(&app, "GET", "/api/stocks", Value::Null).await;
    assert_eq!(list["source"], "sample");
    assert_eq!(list["quotes"].as_array().unwrap().len(), 15);
    let quote = list["quotes"].as_array().unwrap().iter().find(|q| q["symbol"] == "M&M").unwrap();
    for interval in ["5m", "1d"] {
        let (_, chart) = call(&app, "GET", &format!("/api/stocks/M%26M/chart?interval={interval}"), Value::Null).await;
        assert_eq!(chart["source"], "sample");
        let candles = chart["candles"].as_array().unwrap();
        // The clock says Monday, so the last finished session is Friday.
        assert!(candles.last().unwrap()["time"].as_str().unwrap().starts_with("2026-12-25T"));
        assert_eq!(candles.last().unwrap()["close"], quote["last"]);
        assert!(candles.iter().all(|c| {
            let of = |k: &str| c[k].as_i64().unwrap();
            of("low") <= of("open").min(of("close")) && of("high") >= of("open").max(of("close"))
        }));
        assert_eq!(chart["ema50"].as_array().unwrap().len(), candles.len());
        assert_eq!(chart["vwap"].is_null(), interval == "1d");
    }
    assert_eq!(call(&app, "GET", "/api/stocks/NOPE/chart?interval=1d", Value::Null).await.0, StatusCode::NOT_FOUND);
}

/// On a free port: refuses once, serves one canned reply, then refuses again.
async fn fake_news(reply: Value) -> String {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let service = Router::new().fallback(async move || {
        match CALLS.fetch_add(1, Ordering::SeqCst) {
            1 => (StatusCode::OK, reply.to_string()),
            _ => (StatusCode::TOO_MANY_REQUESTS, "slow down".into()),
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });
    url
}

#[tokio::test]
async fn news_is_retried_cleaned_and_cached() {
    let article = |title: &str, url: &str| json!({"title": title, "url": url, "domain": "example.in", "seendate": "20261228T041500Z"});
    let url = fake_news(json!({"articles": [
        article("Infosys  wins a contract", "https://example.in/1"),
        article("INFOSYS WINS A CONTRACT", "https://example.in/2"),
        article("Infosys link", "javascript:alert(1)"),
        article("Something else", "https://example.in/3"),
    ]}))
    .await;
    let app = app_with_news(&url);
    let (status, first) = call(&app, "GET", "/api/stocks/INFY/news", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["articles"].as_array().unwrap().len(), 1);
    assert_eq!(first["articles"][0]["title"], "Infosys wins a contract");
    // The fake service now fails, so this answer can only come from the cache.
    let (_, second) = call(&app, "GET", "/api/stocks/INFY/news", Value::Null).await;
    assert_eq!((second["articles"].clone(), second["stale"].clone()), (first["articles"].clone(), json!(false)));
}

#[tokio::test]
async fn a_news_failure_is_reported_plainly() {
    let (status, body) = call(&app(), "GET", "/api/stocks/INFY/news", Value::Null).await;
    assert_eq!((status, body["code"].as_str()), (StatusCode::BAD_GATEWAY, Some("upstream")));
}

#[tokio::test]
async fn the_trailing_simulation_counts_charges_and_saves_nothing() {
    let app = app();
    let bar = |high: i64, low: i64, close: i64| json!({"high": high, "low": low, "close": close});
    // Closes 1R ahead, then falls back: the fixed plan loses in full, the trail breaks even.
    let input = json!({"entry": 15000, "stop": 13600, "target": 17800,
        "bars": [bar(16600, 14900, 16500), bar(16500, 13500, 13700)]});
    let (status, result) = call(&app, "POST", "/api/trail", input).await;
    assert_eq!(status, StatusCode::OK, "{result}");
    assert_eq!(result["quick_net"], 150 * 65 - 9000);
    assert_eq!(result["fixed_net"], -1400 * 65 - 9000);
    assert_eq!(result["trailing_net"], 140 * 65 - 9000);
    assert_eq!(result["both_net"], 140 * 65 - 9000);
    let (_, trades) = call(&app, "GET", "/api/trades", Value::Null).await;
    assert_eq!(trades, json!([]));
    let bad = json!({"entry": 15000, "stop": 13600, "target": 17800, "bars": []});
    assert_eq!(call(&app, "POST", "/api/trail", bad).await.0, StatusCode::UNPROCESSABLE_ENTITY);
}

mod broker;

async fn log_in(app: &Router) {
    let saved = json!({"app_code": "CODE1", "api_secret": "SECRET1"});
    assert_eq!(call(app, "PUT", "/api/alice-blue", saved).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(app, "GET", "/api/alice-blue/login", Value::Null).await.0, StatusCode::SEE_OTHER);
    let back = "/api/alice-blue/callback?authCode=AUTH1&userId=AB1234";
    assert_eq!(call(app, "GET", back, Value::Null).await.0, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn a_login_brings_real_prices_and_never_reveals_the_secret() {
    let url = broker::start().await;
    let state = build("http://127.0.0.1:1", &url, clock);
    let app = router(state.clone(), None, None);
    log_in(&app).await;
    let (_, status) = call(&app, "GET", "/api/alice-blue", Value::Null).await;
    assert_eq!(status["client_id"], "AB1234", "{status}");
    assert!(!status.to_string().contains("SECRET1") && !status.to_string().contains(broker::SESSION));

    tick(&state).await;
    let (_, status) = call(&app, "GET", "/api/alice-blue", Value::Null).await;
    assert_eq!(status["feed"]["problem"], Value::Null, "{status}");
    assert_eq!(status["feed"]["last_candle"], "2026-12-28T11:29:00");
    assert_eq!((status["feed"]["stale"].clone(), status["feed"]["behind"].clone()), (json!(false), json!([])));
    assert_eq!((status["feed"]["lot_size"].clone(), status["feed"]["option_minutes_today"].clone()), (json!(65), json!(1)));

    let (_, list) = call(&app, "GET", "/api/stocks", Value::Null).await;
    assert_eq!((list["source"].clone(), list["quotes"].as_array().unwrap().len()), (json!("live"), 15), "{list}");
    let quote = &list["quotes"][9];
    assert_eq!((quote["symbol"].clone(), quote["last"].clone()), (json!("M&M"), json!(1234_50)));
    // 2.59% of the index rose from 1,210 to 1,234.50, and the index closed at 24,200 before.
    let points = quote["parts"][0]["points"].as_f64().unwrap();
    assert!((points - 0.0259 * (24.5 / 1210.0) * 24200_00.0).abs() < 1e-6, "{quote}");
    assert_eq!(list["indices"][0], json!({"index": "NIFTY", "last": 24690_00, "previous_close": 24200_00}));
    assert_eq!((quote["time"].clone(), quote["vwap"].clone()), (json!("2026-12-28T11:29:00"), json!(123000.0)));
    let (_, chart) = call(&app, "GET", "/api/stocks/M%26M/chart?interval=5m", Value::Null).await;
    assert_eq!(chart["source"], "live", "{chart}");
    let candles = chart["candles"].as_array().unwrap();
    assert_eq!(candles.last().unwrap()["time"], "2026-12-28T11:25:00");
    assert_eq!(candles.last().unwrap()["volume"], 5 * broker::VOLUME);
    assert_eq!(call(&app, "GET", "/api/stocks/M%26M/chart?interval=1d", Value::Null).await.0, StatusCode::OK);
}

#[tokio::test]
async fn sample_prices_stop_once_alice_blue_is_set_up() {
    let url = broker::start().await;
    let app = router(build("http://127.0.0.1:1", &url, clock), None, None);
    // Nobody pressed Log in here, so a link from another website can't start a session.
    call(&app, "PUT", "/api/alice-blue", json!({"app_code": "CODE1", "api_secret": "SECRET1"})).await;
    call(&app, "GET", "/api/alice-blue/callback?authCode=AUTH1&userId=AB1234", Value::Null).await;
    let (_, status) = call(&app, "GET", "/api/alice-blue", Value::Null).await;
    assert_eq!((status["client_id"].clone(), status["problem"].clone()), (Value::Null, json!("Start the login again from this page.")));
    let (status, body) = call(&app, "GET", "/api/stocks", Value::Null).await;
    assert_eq!((status, body["code"].clone()), (StatusCode::UNAUTHORIZED, json!("login_needed")));

    // A wrong secret is reported in Alice Blue's words.
    call(&app, "PUT", "/api/alice-blue", json!({"app_code": "CODE1", "api_secret": "WRONG"})).await;
    call(&app, "GET", "/api/alice-blue/login", Value::Null).await;
    call(&app, "GET", "/api/alice-blue/callback?authCode=AUTH1&userId=AB1234", Value::Null).await;
    let (_, status) = call(&app, "GET", "/api/alice-blue", Value::Null).await;
    assert_eq!(status["problem"], "Alice Blue said: Invalid auth code");

    assert_eq!(call(&app, "DELETE", "/api/alice-blue", Value::Null).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "GET", "/api/stocks", Value::Null).await.1["source"], "sample");
}

/// The app's own candles written the way TradingView exports a chart.
fn as_chart_file(view: &Value, vwap_shift: f64) -> String {
    let mut file = String::from("time,open,high,low,close,VWAP,Upper Band #1,EMA,EMA,EMA,Volume,Volume MA\n");
    for (i, c) in view["candles"].as_array().unwrap().iter().enumerate() {
        let rupees = |key: &str| c[key].as_f64().unwrap() / 100.0;
        let vwap = view["vwap"][i].as_f64().unwrap() / 100.0 + vwap_shift;
        file += &format!(
            "{}+05:30,{},{},{},{},{vwap},0,0,0,0,{},0\n",
            c["time"].as_str().unwrap(), rupees("open"), rupees("high"), rupees("low"), rupees("close"), c["volume"]
        );
    }
    file
}

async fn upload(app: &Router, file: String) -> (StatusCode, Value) {
    let request = Request::post("/api/nifty/import").header("host", "localhost:8787").body(Body::from(file)).unwrap();
    send(app, request).await
}

#[tokio::test]
async fn the_chart_check_passes_only_when_a_file_agrees() {
    let url = broker::start().await;
    let state = build("http://127.0.0.1:1", &url, clock);
    let app = router(state.clone(), None, None);
    assert_eq!(upload(&app, "time".into()).await.0, StatusCode::BAD_REQUEST, "samples can't be matched");
    log_in(&app).await;
    tick(&state).await;

    let (status, view) = call(&app, "GET", "/api/nifty", Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    let last = view["candles"].as_array().unwrap().last().unwrap();
    // 11:25 to 11:29 is saved by 11:30, so that candle has closed.
    assert_eq!((last["time"].clone(), last["volume"].clone()), (json!("2026-12-28T11:25:00"), json!(50 * 5 * broker::VOLUME)));
    assert_eq!(view["match"]["passed"], false);

    let (status, wrong) = upload(&app, as_chart_file(&view, 90.0)).await;
    assert_eq!(status, StatusCode::OK, "{wrong}");
    assert!(!wrong["differences"].as_array().unwrap().is_empty());
    assert_eq!(wrong["match"]["passed"], false);

    let (_, right) = upload(&app, as_chart_file(&view, 0.0)).await;
    assert_eq!((right["compared"].clone(), right["match"]["passed"].clone()), (right["agreed"].clone(), json!(true)), "{right}");

    let (_, one) = call(&app, "POST", "/api/nifty/checks", json!({"time": "2026-12-28T11:25:00", "agrees": false})).await;
    assert_eq!(one["agreed"].as_i64().unwrap() + 1, one["compared"].as_i64().unwrap());
    let (_, cleared) = call(&app, "DELETE", "/api/nifty/checks", Value::Null).await;
    assert_eq!((cleared["compared"].clone(), cleared["passed"].clone()), (json!(0), json!(false)));
}

#[tokio::test]
async fn the_decision_waits_and_says_why() {
    let sample = app();
    let (status, view) = call(&sample, "GET", "/api/signal", Value::Null).await;
    assert_eq!(
        (status, view["decision"].clone(), view["reasons"][0]["why"].clone()),
        (StatusCode::OK, json!("wait"), json!("sample"))
    );

    let url = broker::start().await;
    let state = build("http://127.0.0.1:1", &url, clock);
    let app = router(state.clone(), None, None);
    log_in(&app).await;
    tick(&state).await;
    let levels = json!({"resistance": 27000_00, "support": 25000_00});
    assert_eq!(call(&app, "PUT", "/api/signal/levels", levels).await.0, StatusCode::NO_CONTENT);
    let event = json!({"id": id(9), "at": "2026-12-28T11:50:00", "name": "RBI speech"});
    assert_eq!(call(&app, "POST", "/api/events", event).await.0, StatusCode::CREATED);
    call(&app, "POST", "/api/trades", trade(1, "10:00", None)).await;

    let (_, view) = call(&app, "GET", "/api/signal", Value::Null).await;
    assert_eq!(view["reasons"][1]["why"], "settings_needed");
    let (_, mut settings) = call(&app, "GET", "/api/settings", Value::Null).await;
    settings["values"]["lot_size"] = json!(75);
    call(&app, "PUT", "/api/settings", settings).await;
    let (_, view) = call(&app, "GET", "/api/signal", Value::Null).await;
    assert_eq!(view["reasons"][1], json!({"why": "lot_size", "settings": 75, "broker": 65}));
    let why: Vec<_> = view["reasons"].as_array().unwrap().iter().map(|r| r["why"].as_str().unwrap()).collect();
    assert_eq!(&why[..4], ["chart_not_matched", "lot_size", "blocked", "event"], "{view}");
    assert_eq!(
        (view["decision"].clone(), view["candle"]["time"].clone()),
        (json!("wait"), json!("2026-12-28T11:25:00"))
    );
    assert_eq!(view["sides"][0]["rules"].as_array().unwrap().len(), 5);
    assert!(view["exits"][id(1)].is_array());

    let (status, replay) = call(&app, "GET", "/api/signal/replay?day=2026-12-24", Value::Null).await;
    assert_eq!((status, replay["candles"].clone()), (StatusCode::OK, json!(75)), "{replay}");
    let bad = json!({"resistance": 25000_00, "support": 26000_00});
    assert_eq!(call(&app, "PUT", "/api/signal/levels", bad).await.0, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn options_are_live_or_absent() {
    let (status, body) = call(&app(), "GET", "/api/options", Value::Null).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let url = broker::start().await;
    let state = build("http://127.0.0.1:1", &url, clock);
    let app = router(state.clone(), None, None);
    log_in(&app).await;
    tick(&state).await;
    // Monday buys next week's expiry.
    let (status, chain) = call(&app, "GET", "/api/options", Value::Null).await;
    assert_eq!((status, chain["expiry"].clone(), chain["expiry_ok"].clone()), (StatusCode::OK, json!("2027-01-05"), json!(true)), "{chain}");
    // ATM is the strike nearest to Nifty itself, though the options here are priced around 26000.
    let (_, smc) = call(&app, "GET", "/api/smc?minutes=5", Value::Null).await;
    let nearest = (smc["last"].as_i64().unwrap() + 25_00) / 50_00 * 50;
    assert_eq!((chain["atm"].clone(), chain["strikes"].as_array().unwrap().len()), (json!(nearest), 21));
    let atm = &chain["strikes"][10];
    assert_eq!((atm["ce"]["last"].clone(), atm["ce"]["buildup"].clone()), (json!(130_00), json!("long_buildup")));
    assert!((atm["ce"]["delta"].as_f64().unwrap() - 0.5).abs() < 0.02, "{atm}");
    let (_, near) = call(&app, "GET", "/api/options?expiry=2026-12-29", Value::Null).await;
    assert_eq!(near["expiry_ok"], false);
    assert_eq!(call(&app, "GET", "/api/options?expiry=2026-12-30", Value::Null).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn smc_uses_closed_candles_and_labels_the_rest_as_forming() {
    let url = broker::start().await;
    let state = build("http://127.0.0.1:1", &url, clock);
    let app = router(state.clone(), None, None);
    log_in(&app).await;
    tick(&state).await;
    // It's 11:30, so the last closed 15-minute candle began at 11:15.
    for (minutes, last) in [(5, "2026-12-28T11:25:00"), (15, "2026-12-28T11:15:00")] {
        let (status, view) = call(&app, "GET", &format!("/api/smc?minutes={minutes}"), Value::Null).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(view["candles"].as_array().unwrap().last().unwrap()["time"], last);
        let marks = view["marks"].as_array().unwrap();
        assert!(!marks.is_empty() && marks.iter().all(|m| m["confirmed"].as_str().unwrap() <= last));
        assert!(view["forming"].as_array().unwrap().iter().all(|m| m["confirmed"].as_str().unwrap() > last));
    }
    assert_eq!(call(&app, "GET", "/api/smc?minutes=7", Value::Null).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_review_covers_logged_trades_and_keeps_decisions() {
    let url = broker::start().await;
    let state = build("http://127.0.0.1:1", &url, clock);
    let app = router(state.clone(), None, None);
    log_in(&app).await;
    tick(&state).await;
    call(&app, "POST", "/api/trades", trade(1, "10:00", Some(("10:20", 16000)))).await;
    let (_, view) = call(&app, "GET", "/api/review", Value::Null).await;
    let count = |name: &str| view["groups"].as_array().unwrap().iter().find(|g| g["name"] == name).unwrap()["trades"].as_i64().unwrap();
    // The candles before this entry are saved, so it lands in exactly one of the two sweep groups.
    assert_eq!((count("all"), count("with_sweep") + count("without_sweep")), (1, 1), "{view}");

    let keep = json!({"decision": "keep", "note": " Works "});
    assert_eq!(call(&app, "PUT", "/api/review/volume", keep.clone()).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "PUT", "/api/review/unknown", keep).await.0, StatusCode::NOT_FOUND);
    let (_, view) = call(&app, "GET", "/api/review", Value::Null).await;
    assert_eq!(view["decisions"][0]["note"], "Works");
}

/// An open 26000 call bought at 150 at 11:00 with its stop at 136, and the same stop at the broker.
async fn with_open_trade(switches: Value) -> (App, Router, broker::SharedDesk) {
    let desk = broker::SharedDesk::default();
    {
        let mut desk = desk.lock().unwrap();
        desk.orders = vec![broker::stop_order("136.00", "134.50")];
        (desk.held, desk.premium) = (65, 150.0);
    }
    let url = broker::start_with(desk.clone()).await;
    let state = build("http://127.0.0.1:1", &url, clock);
    let app = router(state.clone(), None, None);
    log_in(&app).await;
    tick(&state).await;
    assert_eq!(call(&app, "POST", "/api/trades", trade(1, "11:00", None)).await.0, StatusCode::CREATED);
    assert_eq!(call(&app, "PUT", "/api/exits/switches", switches).await.0, StatusCode::NO_CONTENT);
    (state, app, desk)
}

/// One look at the trade at a time of day, with the option at a price.
async fn look(state: &App, desk: &broker::SharedDesk, time: &str, premium: f64) {
    {
        let mut desk = desk.lock().unwrap();
        (desk.premium, desk.time) = (premium, time[..5].to_owned());
    }
    round(state, format!("2026-12-28T{time}").parse().unwrap()).await;
}

async fn message(app: &Router) -> String {
    let (_, view) = call(app, "GET", "/api/exits", Value::Null).await;
    view["trades"][0]["message"].as_str().unwrap_or_default().to_owned()
}

#[tokio::test]
async fn no_order_is_touched_while_the_switches_are_off() {
    let desk = broker::SharedDesk::default();
    let url = broker::start_with(desk.clone()).await;
    let state = build("http://127.0.0.1:1", &url, clock);
    let app = router(state.clone(), None, None);
    log_in(&app).await;
    tick(&state).await;
    let (_, view) = call(&app, "GET", "/api/exits", Value::Null).await;
    assert_eq!(view["switches"], json!({"target": false, "trailing": false}), "a new data file starts with both off");
    call(&app, "POST", "/api/trades", trade(1, "11:00", None)).await;
    desk.lock().unwrap().orders = vec![broker::stop_order("136.00", "134.50")];
    for (time, price) in [("11:34:55", 200.0), ("11:35:00", 400.0)] {
        look(&state, &desk, time, price).await;
    }
    assert!(desk.lock().unwrap().changes.is_empty());
    assert!(message(&app).await.starts_with("Both switches are off"));
}

#[tokio::test]
async fn a_real_stop_follows_five_minute_closes() {
    let (state, app, desk) = with_open_trade(json!({"target": false, "trailing": true})).await;
    // 165 is over 1R ahead, but the candle hasn't closed.
    look(&state, &desk, "11:34:55", 165.0).await;
    assert!(desk.lock().unwrap().changes.is_empty());
    look(&state, &desk, "11:35:00", 165.0).await;
    {
        let desk = desk.lock().unwrap();
        assert_eq!(desk.changes.len(), 1, "{:?}", desk.changes);
        let change = &desk.changes[0];
        assert_eq!((change["brokerOrderId"].clone(), change["orderType"].clone(), change["quantity"].clone()), (json!("ORDER1"), json!("SL"), json!(65)));
        // Entry plus charges, with the trader's own 1.50 between trigger and limit.
        assert_eq!((change["slTriggerPrice"].clone(), change["price"].clone()), (json!("151.40"), json!("149.90")));
    }
    // A fall doesn't lower it, and the next close 2R ahead starts the trail.
    look(&state, &desk, "11:35:05", 155.0).await;
    look(&state, &desk, "11:39:58", 180.0).await;
    look(&state, &desk, "11:40:03", 181.0).await;
    look(&state, &desk, "11:40:08", 181.0).await;
    let changes = desk.lock().unwrap().changes.clone();
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert_eq!(changes[1]["slTriggerPrice"], "166.00");
    let (_, view) = call(&app, "GET", "/api/exits", Value::Null).await;
    assert_eq!(view["log"][0]["message"], "Asked Alice Blue to raise the stop from 151.40 to 166.00.");
    assert_eq!(view["log"][0]["real"], true);
}

#[tokio::test]
async fn both_switches_sell_at_the_far_target_and_restore_the_stop() {
    let (state, _, desk) = with_open_trade(json!({"target": true, "trailing": true})).await;
    // Four times the first risk of 14 above 150.
    look(&state, &desk, "11:31:00", 206.5).await;
    let order = desk.lock().unwrap().orders[0].clone();
    assert_eq!((order["orderType"].clone(), order["price"].clone()), (json!("LIMIT"), json!("206.00")));
    look(&state, &desk, "11:31:05", 200.0).await;
    let order = desk.lock().unwrap().orders[0].clone();
    assert_eq!((order["orderType"].clone(), order["slTriggerPrice"].clone(), order["price"].clone()), (json!("SL"), json!("136.00"), json!("134.50")));
}

#[tokio::test]
async fn anything_unexpected_leaves_the_order_alone() {
    type Change = fn(&mut broker::Desk);
    let cases: [(&str, Change); 9] = [
        ("No open sell order", |d| d.orders.clear()),
        ("No open sell order", |d| d.orders[0]["orderStatus"] = json!("complete")),
        ("more than one open sell order", |d| d.orders.push(broker::stop_order("130.00", "129.00"))),
        ("has triggered", |d| d.orders[0]["orderStatus"] = json!("open")),
        ("for 130 units", |d| d.orders[0]["quantity"] = json!(130)),
        ("with 20 filled", |d| d.orders[0]["filledQuantity"] = json!(20)),
        ("isn't a stop-limit", |d| d.orders[0]["orderType"] = json!("LIMIT")),
        ("changed format", |d| d.orders[0]["transactionType"] = json!(null)),
        // Already sold by hand: moving the leftover order nearer could open a short position.
        ("shows 0 units", |d| d.held = 0),
    ];
    for (reason, change) in cases {
        let (state, app, desk) = with_open_trade(json!({"target": true, "trailing": true})).await;
        change(&mut desk.lock().unwrap());
        look(&state, &desk, "11:31:00", 210.0).await;
        assert!(message(&app).await.contains(reason), "{reason}: {}", message(&app).await);
        assert!(desk.lock().unwrap().changes.is_empty(), "{reason}");
    }
}

#[tokio::test]
async fn a_change_that_does_not_happen_is_not_repeated_forever() {
    let (state, app, desk) = with_open_trade(json!({"target": true, "trailing": true})).await;
    desk.lock().unwrap().ignores_changes = true;
    for minute in 31..40 {
        for second in [0, 5, 30] {
            look(&state, &desk, &format!("11:{minute}:{second:02}"), 210.0).await;
        }
    }
    assert_eq!(desk.lock().unwrap().changes.len(), 3);
    assert!(message(&app).await.contains("isn't carrying out the change"));
}

#[tokio::test]
async fn paper_trades_only_say_what_would_happen() {
    let (state, app, desk) = with_open_trade(json!({"target": true, "trailing": true})).await;
    let mut paper = trade(1, "11:00", None);
    (paper["mode"], paper["version"]) = (json!("paper"), json!(1));
    assert_eq!(call(&app, "PUT", &format!("/api/trades/{}", id(1)), paper).await.0, StatusCode::OK);
    look(&state, &desk, "11:34:55", 165.0).await;
    look(&state, &desk, "11:35:00", 165.0).await;
    assert_eq!(message(&app).await, "Paper: would raise the stop from 136.00 to 151.40.");
    look(&state, &desk, "11:35:05", 151.0).await;
    assert_eq!(message(&app).await, "Paper: the stop at 151.40 was reached with the price at 151.00.");
    assert!(desk.lock().unwrap().changes.is_empty());
}

#[tokio::test]
async fn an_old_or_undated_price_changes_nothing() {
    for (time, reason) in [("11:25", "last price is from 11:25"), ("11:34", "app's clock says 11:31"), ("", "didn't say how old")] {
        let (state, app, desk) = with_open_trade(json!({"target": true, "trailing": true})).await;
        {
            let mut desk = desk.lock().unwrap();
            (desk.premium, desk.time) = (210.0, time.to_owned());
        }
        round(&state, "2026-12-28T11:31:00".parse().unwrap()).await;
        assert!(message(&app).await.contains(reason), "{}", message(&app).await);
        assert!(desk.lock().unwrap().changes.is_empty());
    }
}

#[tokio::test]
async fn a_sold_option_is_never_told_to_get_another_stop() {
    let (state, app, desk) = with_open_trade(json!({"target": true, "trailing": true})).await;
    {
        let mut desk = desk.lock().unwrap();
        desk.orders[0]["orderStatus"] = json!("complete");
        desk.held = 0;
    }
    look(&state, &desk, "11:31:00", 210.0).await;
    assert_eq!(message(&app).await, "Alice Blue shows this option is sold. Close the trade in the log.");
}

#[tokio::test]
async fn a_missing_stop_is_asked_for_until_it_is_back() {
    let (state, app, desk) = with_open_trade(json!({"target": true, "trailing": true})).await;
    look(&state, &desk, "11:31:00", 206.5).await;
    desk.lock().unwrap().ignores_changes = true;
    // Even with the switches turned off in between.
    let off = json!({"target": false, "trailing": false});
    assert_eq!(call(&app, "PUT", "/api/exits/switches", off).await.0, StatusCode::NO_CONTENT);
    for second in (5..55).step_by(5) {
        look(&state, &desk, &format!("11:31:{second:02}"), 200.0).await;
    }
    assert!(message(&app).await.contains("There may be no stop"));
    assert_eq!(desk.lock().unwrap().changes.len(), 6, "one for the target, then one every ten seconds");
    desk.lock().unwrap().ignores_changes = false;
    look(&state, &desk, "11:32:05", 200.0).await;
    look(&state, &desk, "11:32:10", 200.0).await;
    look(&state, &desk, "11:32:15", 200.0).await;
    assert_eq!(desk.lock().unwrap().orders[0]["orderType"], "SL");
    assert!(message(&app).await.starts_with("Both switches are off"));
}

#[tokio::test]
async fn a_paper_trade_changed_to_live_starts_again() {
    let (state, app, desk) = with_open_trade(json!({"target": true, "trailing": true})).await;
    let mut edit = trade(1, "11:00", None);
    (edit["mode"], edit["version"]) = (json!("paper"), json!(1));
    assert_eq!(call(&app, "PUT", &format!("/api/trades/{}", id(1)), edit.clone()).await.0, StatusCode::OK);
    look(&state, &desk, "11:31:00", 210.0).await;
    assert!(message(&app).await.contains("would sell at the target"));
    (edit["mode"], edit["version"]) = (json!("live"), json!(2));
    assert_eq!(call(&app, "PUT", &format!("/api/trades/{}", id(1)), edit).await.0, StatusCode::OK);
    look(&state, &desk, "11:31:05", 155.0).await;
    assert_eq!(message(&app).await, "Watching. Your stop is at 136.00.");
}

#[tokio::test]
async fn trades_survive_a_restart_of_the_app_or_the_database() {
    let database = new_database();
    let nowhere = "http://127.0.0.1:1";
    let app = router(build_on(database.clone(), nowhere, nowhere, clock), None, None);
    assert_eq!(call(&app, "POST", "/api/trades", trade(1, "11:00", None)).await.0, StatusCode::CREATED);
    let before = call(&app, "GET", "/api/trades", Value::Null).await.1;

    // Every connection to these tables ends, as when Postgres restarts.
    let tables = database.rsplit_once("search_path=").unwrap().1.trim_end_matches('\'').to_owned();
    blocking(move || {
        let mut admin = Client::connect(&test_server(), NoTls).unwrap();
        let find = "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE application_name = $1";
        assert!(!admin.query(find, &[&tables]).unwrap().is_empty());
    });
    assert_eq!(call(&app, "GET", "/api/trades", Value::Null).await, (StatusCode::OK, before.clone()));

    let restarted = router(build_on(database, nowhere, nowhere, clock), None, None);
    assert_eq!(call(&restarted, "GET", "/api/trades", Value::Null).await.1, before);
}
