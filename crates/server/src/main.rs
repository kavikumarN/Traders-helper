use std::{env, error::Error, net::Ipv4Addr, path::PathBuf};

use server::{App, GDELT, GDELT_GAP, NewsFeed, Store, ist_now, router};
use tracing_subscriber::EnvFilter;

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
    let store = Store::open(&data_dir.join("traders-helper.db"))?;
    let news = NewsFeed::new(&env::var("NEWS_URL").unwrap_or_else(|_| GDELT.into()), GDELT_GAP)?;
    let web_dir = web_dir.join("index.html").exists().then_some(web_dir);
    if web_dir.is_none() {
        tracing::warn!("the web app isn't built, so only the API is available");
    }

    // Loopback only: the app has no login and holds private trading records.
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
    tracing::info!("open http://localhost:{port}");
    axum::serve(listener, router(App::new(store, news, ist_now), web_dir))
        .with_graceful_shutdown(async {
            if let Err(error) = tokio::signal::ctrl_c().await {
                tracing::error!(%error, "can't listen for Ctrl+C");
                std::future::pending::<()>().await;
            }
        })
        .await?;
    Ok(())
}
