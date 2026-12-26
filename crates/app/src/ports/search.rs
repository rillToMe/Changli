//! Pencarian web atas satu kueri. Adapter tidak menerima metadata WhatsApp.

use async_trait::async_trait;

pub fn valid_query(query: &str) -> bool {
    !query.trim().is_empty()
        && query.chars().count() <= 600
        && query.split_whitespace().count() <= 75
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub date: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchError {
    Unauthorized,
    RateLimited,
    Unavailable,
    InvalidQuery,
}

#[async_trait]
pub trait WebSearch: Send + Sync {
    async fn search(&self, query: &str) -> Result<Vec<SearchHit>, SearchError>;
}
