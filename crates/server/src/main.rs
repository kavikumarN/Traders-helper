use std::{
    env,
    error::Error,
    net::{IpAddr, Ipv4Addr},
    path::PathBuf,
    time::Duration,
};

use server::{AliceBlue, App, AppError, Endpoints, GDELT, GDELT_GAP, NewsFeed, Store, collect, guard, ist_now, router};
use tracing_subscriber::EnvFilter;

/// After a restart of the computer, the database can take longer to start than this app.
fn open_store(url: &str) -> Result<Store, AppError> {
    for _ in 0..30 {
        match Store::open(url) {
            Err(AppError::Db(error)) => tracing::warn!(%error, "waiting for the database"),
            other => return other,
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    Store::open(url)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();

    let port: u16 = env::var("PORT").map_or(Ok(8787), |p| p.parse())?;
    let data_dir = PathBuf::from(env::var("DATA_DIR").unwrap_or_else(|_| "data".into()));
    let web_dir = PathBuf::from(env::var("WEB_DIR").unwrap_or_else(|_| "apps/web/dist".into()));

    std::fs::create_dir_all(&data_dir)?;
    let database = env::var("DATABASE_URL").map_err(|_| "set DATABASE_URL to a Postgres address; the README has an example")?;
    let store = tokio::task::spawn_blocking(move || open_store(&database)).await??;
    let news = NewsFeed::new(&env::var("NEWS_URL").unwrap_or_else(|_| GDELT.into()), GDELT_GAP)?;
    let mut endpoints = Endpoints::default();
    for (name, address) in [
        ("ALICE_BLUE_API", &mut endpoints.api),
        ("ALICE_BLUE_LOGIN", &mut endpoints.login),
        ("ALICE_BLUE_CONTRACTS", &mut endpoints.contracts),
    ] {
        if let Ok(other) = env::var(name) {
            tracing::warn!(name, "using a stand-in for Alice Blue");
            *address = other;
        }
    }
    let alice = AliceBlue::new(endpoints, Some(data_dir.join("alice-blue.json")))?;
    let app = App::new(store, news, alice, ist_now);
    tokio::spawn(collect(app.clone()));
    tokio::spawn(guard(app.clone()));
    let web_dir = web_dir.join("index.html").exists().then_some(web_dir);
    if web_dir.is_none() {
        tracing::warn!("the web app isn't built, so only the API is available");
    }

    let private_host = env::var("PRIVATE_HOST").ok().filter(|h| !h.is_empty());
    if let Some(host) = &private_host {
        tracing::info!("also opens at https://{host}");
    }

    // Loopback only: the app has no login and holds private trading records. The Docker image listens on
    // all of the container's addresses, and compose.yaml publishes the port on the computer's loopback.
    let address = env::var("BIND_ADDRESS").map_or(Ok(IpAddr::V4(Ipv4Addr::LOCALHOST)), |a| a.parse())?;
    let listener = tokio::net::TcpListener::bind((address, port)).await?;
    tracing::info!("open http://localhost:{port}");
    axum::serve(listener, router(app, web_dir, private_host))
        .with_graceful_shutdown(async {
            if let Err(error) = tokio::signal::ctrl_c().await {
                tracing::error!(%error, "can't listen for Ctrl+C");
                std::future::pending::<()>().await;
            }
        })
        .await?;
    Ok(())
}
