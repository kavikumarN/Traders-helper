//! Headlines from the GDELT Project, a free index of world news. Its terms allow any use without a
//! fee, as long as GDELT is credited with a link. Only the headline, site and link are kept:
//! the articles belong to their publishers.

use std::{collections::HashMap, sync::Arc, time::Duration};

use chrono::{DateTime, NaiveDateTime, Utc};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use tokio::{sync::Mutex, time::Instant};

use crate::{error::AppError, market::Stock};

pub const GDELT: &str = "https://api.gdeltproject.org/api/v2/doc/doc";

const FRESH_FOR: Duration = Duration::from_secs(15 * 60);
/// GDELT asks for at most one request every five seconds.
pub const GDELT_GAP: Duration = Duration::from_secs(6);
const TIMEOUT: Duration = Duration::from_secs(45);
/// GDELT is a busy shared service that often refuses a first request, so quick failures are retried.
const ATTEMPTS: usize = 3;
const RETRY_WITHIN: Duration = Duration::from_secs(40);
const MAX_ARTICLES: usize = 25;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Article {
    pub title: String,
    pub url: String,
    pub site: String,
    /// When GDELT first saw the article, in UTC.
    pub seen_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize)]
pub struct News {
    pub articles: Vec<Article>,
    pub fetched_at: DateTime<Utc>,
    /// True when a refresh failed and these are the last headlines that loaded.
    pub stale: bool,
}

#[derive(Clone)]
pub struct NewsFeed {
    client: reqwest::Client,
    endpoint: String,
    gap: Duration,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    last_request: Option<Instant>,
    cache: HashMap<&'static str, (Instant, News)>,
}

#[derive(Deserialize)]
struct Reply {
    #[serde(default)]
    articles: Vec<RawArticle>,
}

#[derive(Deserialize)]
struct RawArticle {
    title: String,
    url: String,
    #[serde(default)]
    domain: String,
    seendate: String,
}

impl NewsFeed {
    pub fn new(endpoint: &str, gap: Duration) -> Result<Self, reqwest::Error> {
        let client = reqwest::Client::builder().timeout(TIMEOUT).user_agent("traders-helper/0.1").build()?;
        Ok(Self { client, endpoint: endpoint.to_owned(), gap, state: Arc::default() })
    }

    /// The lock is held while fetching, so requests go out one at a time and a second
    /// request for the same stock finds the first one's answer in the cache.
    pub async fn for_stock(&self, stock: &'static Stock) -> Result<News, AppError> {
        let mut state = self.state.lock().await;
        if let Some((at, news)) = state.cache.get(stock.symbol)
            && at.elapsed() < FRESH_FOR
        {
            return Ok(news.clone());
        }
        let started = Instant::now();
        let mut attempt = 1;
        let result = loop {
            if let Some(last) = state.last_request {
                tokio::time::sleep_until(last + self.gap).await;
            }
            let result = self.fetch(stock).await;
            state.last_request = Some(Instant::now());
            if result.is_ok() || attempt == ATTEMPTS || started.elapsed() > RETRY_WITHIN {
                break result;
            }
            attempt += 1;
        };
        match result {
            Ok(articles) => {
                let news = News { articles, fetched_at: Utc::now(), stale: false };
                state.cache.insert(stock.symbol, (Instant::now(), news.clone()));
                Ok(news)
            }
            Err(error) => {
                tracing::warn!(stock = stock.symbol, error, attempt, "news request failed");
                match state.cache.get(stock.symbol) {
                    Some((_, old)) => Ok(News { stale: true, ..old.clone() }),
                    None => Err(AppError::Upstream("The news service didn't answer. Try again in a minute.".into())),
                }
            }
        }
    }

    async fn fetch(&self, stock: &Stock) -> Result<Vec<Article>, String> {
        let query = format!("\"{}\" sourcecountry:IN sourcelang:english", stock.news_phrase);
        let url = Url::parse_with_params(
            &self.endpoint,
            [
                ("query", query.as_str()),
                ("mode", "artlist"),
                ("format", "json"),
                ("sort", "datedesc"),
                ("timespan", "3d"),
                ("maxrecords", "75"),
            ],
        )
        .map_err(|e| e.to_string())?;
        let response = self.client.get(url).send().await.map_err(|e| e.to_string())?;
        let status = response.status();
        let body = response.text().await.map_err(|e| e.to_string())?;
        // GDELT reports bad queries as plain text with a success status.
        let reply: Reply = serde_json::from_str(&body)
            .map_err(|_| format!("status {status}: {}", body.chars().take(200).collect::<String>()))?;
        Ok(clean(reply.articles, stock.news_phrase))
    }
}

/// Keeps headlines that name the company, drops repeats of the same story, and refuses links
/// that aren't web pages.
fn clean(raw: Vec<RawArticle>, phrase: &str) -> Vec<Article> {
    let mut articles: Vec<Article> = Vec::new();
    let first_word = phrase.split(' ').next().unwrap_or(phrase).to_lowercase();
    for item in raw {
        let title = item.title.split_whitespace().collect::<Vec<_>>().join(" ");
        let web = Url::parse(&item.url).is_ok_and(|u| matches!(u.scheme(), "http" | "https"));
        let Ok(seen) = NaiveDateTime::parse_from_str(&item.seendate, "%Y%m%dT%H%M%SZ") else { continue };
        let repeat = articles.iter().any(|a| a.title.eq_ignore_ascii_case(&title));
        if web && !repeat && title.to_lowercase().contains(&first_word) {
            articles.push(Article { title, url: item.url, site: item.domain, seen_at: seen.and_utc() });
        }
    }
    articles.truncate(MAX_ARTICLES);
    articles
}
