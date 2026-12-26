//! Runs the tests' stand-in for Alice Blue on port 8790, to try the app without an account.
//! See "Develop" in the README.

#[path = "../tests/broker/mod.rs"]
mod broker;

use axum::{extract::Query, response::Redirect, routing::get};
use std::collections::HashMap;

/// Skips the password page and sends the browser straight back.
async fn login(Query(_): Query<HashMap<String, String>>) -> Redirect {
    let port = std::env::var("PORT").unwrap_or_else(|_| "8787".into());
    Redirect::to(&format!("http://127.0.0.1:{port}/api/alice-blue/callback?authCode=AUTH1&userId=AB1234"))
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:8790").await?;
    println!("Use app code CODE1 and secret SECRET1.");
    axum::serve(listener, broker::routes(broker::SharedDesk::default()).route("/login", get(login))).await
}
