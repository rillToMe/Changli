//! Pencarian web Brave. Hanya kirim kueri dan jangan buka tautan hasil pencarian.

use std::sync::LazyLock;
use std::time::Duration;

use async_trait::async_trait;
use changli_app::ports::search::{SearchError, SearchHit, WebSearch, valid_query};
use regex::Regex;
use reqwest::{Client, Url, header::HeaderValue, redirect::Policy};
use serde_json::Value;

const ENDPOINT: &str = "https://api.search.brave.com/res/v1/web/search";
const MAX_BYTES: usize = 512 * 1024;
const MAX_HITS: usize = 5;

pub struct BraveSearch {
    client: Client,
    token: HeaderValue,
}

impl BraveSearch {
    pub fn new(key: &str) -> anyhow::Result<Self> {
        let key = key.trim();
        anyhow::ensure!(!key.is_empty(), "API key Brave Search kosong");
        let mut token = HeaderValue::from_str(key)?;
        token.set_sensitive(true);
        // Jangan teruskan X-Subscription-Token jika endpoint memberi redirect.
        let builder = Client::builder();
        #[cfg(test)]
        let builder = builder.no_proxy();
        let client = builder
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(8))
            .build()?;
        Ok(Self { client, token })
    }

    async fn request(&self, endpoint: &str, query: &str) -> Result<Vec<SearchHit>, SearchError> {
        let query = query.trim();
        if !valid_query(query) {
            return Err(SearchError::InvalidQuery);
        }
        let mut response = self
            .client
            .get(endpoint)
            .header("Accept", "application/json")
            .header("X-Subscription-Token", self.token.clone())
            .query(&[
                ("q", query),
                ("country", "ALL"),
                ("count", &MAX_HITS.to_string()),
                ("text_decorations", "false"),
                ("result_filter", "web"),
                ("extra_snippets", "false"),
            ])
            .send()
            .await
            .map_err(|_| SearchError::Unavailable)?;
        let status = response.status().as_u16();
        match status {
            200 | 400 | 404 | 422 => (),
            401 | 403 => return Err(SearchError::Unauthorized),
            402 | 429 => return Err(SearchError::RateLimited),
            _ => return Err(SearchError::Unavailable),
        }
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| SearchError::Unavailable)?
        {
            if body.len() + chunk.len() > MAX_BYTES {
                return Err(SearchError::Unavailable);
            }
            body.extend_from_slice(&chunk);
        }
        let data: Value = serde_json::from_slice(&body).map_err(|_| SearchError::Unavailable)?;
        // Brave mengembalikan 422 juga untuk token yang tidak valid.
        if status != 200 {
            return Err(match data["error"]["code"].as_str() {
                Some(
                    "SUBSCRIPTION_TOKEN_INVALID"
                    | "SUBSCRIPTION_NOT_FOUND"
                    | "OPTION_NOT_IN_PLAN"
                    | "RESOURCE_NOT_ALLOWED",
                ) => SearchError::Unauthorized,
                Some(
                    "CREDIT_EXHAUSTED" | "USAGE_LIMIT_EXCEEDED" | "RATE_LIMITED" | "QUOTA_LIMITED",
                ) => SearchError::RateLimited,
                _ if matches!(status, 400 | 422) => SearchError::InvalidQuery,
                _ => SearchError::Unavailable,
            });
        }
        parse_hits(&data)
    }
}

#[async_trait]
impl WebSearch for BraveSearch {
    async fn search(&self, query: &str) -> Result<Vec<SearchHit>, SearchError> {
        self.request(ENDPOINT, query).await
    }
}

fn plain_text(raw: &str, limit: usize) -> String {
    static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"</?[a-zA-Z][^>]*>").unwrap());
    TAGS.replace_all(raw, "")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(limit)
        .collect()
}

fn parse_hits(data: &Value) -> Result<Vec<SearchHit>, SearchError> {
    if data["web"].is_null() && data["type"] == "search" {
        return Ok(vec![]);
    }
    let rows = data["web"]["results"]
        .as_array()
        .ok_or(SearchError::Unavailable)?;
    let mut hits = Vec::new();
    for row in rows {
        let Some(raw) = row["url"].as_str() else {
            continue;
        };
        if raw.len() > 2048
            || raw.chars().any(char::is_whitespace)
            || raw.chars().any(char::is_control)
        {
            continue;
        }
        let Ok(url) = Url::parse(raw) else { continue };
        if !matches!(url.scheme(), "https" | "http")
            || url.as_str().len() > 2048
            || !url.has_host()
            || !url.username().is_empty()
            || url.password().is_some()
            || hits.iter().any(|hit: &SearchHit| hit.url == url.as_str())
        {
            continue;
        }
        let title = plain_text(row["title"].as_str().unwrap_or_default(), 180);
        if title.is_empty() {
            continue;
        }
        let snippet = plain_text(row["description"].as_str().unwrap_or_default(), 600);
        let date = row["page_age"]
            .as_str()
            .or_else(|| row["age"].as_str())
            .map(|s| plain_text(s, 40))
            .filter(|s| !s.is_empty());
        hits.push(SearchHit {
            title,
            url: url.to_string(),
            snippet,
            date,
        });
        if hits.len() == MAX_HITS {
            break;
        }
    }
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    use serde_json::json;

    use super::*;

    async fn mock(status: u16, body: &str) -> (String, Result<Vec<SearchHit>, SearchError>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!(
            "http://{}/res/v1/web/search",
            listener.local_addr().unwrap()
        );
        let response = format!(
            "HTTP/1.1 {status} Mock\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut request = String::new();
            for line in BufReader::new(&stream).lines() {
                let line = line.unwrap();
                if line.is_empty() {
                    break;
                }
                request.push_str(&line);
                request.push('\n');
            }
            stream.write_all(response.as_bytes()).unwrap();
            request
        });
        let client = BraveSearch::new("mock-key").unwrap();
        assert!(client.token.is_sensitive());
        let result = client.request(&endpoint, "Rust & C++").await;
        (worker.join().unwrap(), result)
    }

    #[tokio::test]
    async fn uses_brave_web_search_contract_and_filters_unusable_results() {
        let body = json!({"web":{"results":[
            {"title":"<strong>Rust</strong>  &amp; C++", "url":"https://example.com/doc", "description":"Satu\ndua\u{202e}.", "page_age":"2026-01-01", "age":"yesterday"},
            {"title":"Salinan", "url":"https://EXAMPLE.COM/doc"},
            {"title":"Data", "url":"data:text/plain,halo"},
            {"title":"Alamat rusak", "url":"https://example.com/\nlink"},
            {"title":"Privat", "url":"https://user:pass@example.com"},
            {"title":"Alamat kosong"},
            {"title":"Berita", "url":"http://news.example.org/", "age":"2 jam lalu"}
        ]}});
        let (request, result) = mock(200, &body.to_string()).await;
        let first = request.lines().next().unwrap();
        assert!(first.starts_with("GET /res/v1/web/search?q=Rust+%26+C%2B%2B&"));
        assert!(!first.contains("mock-key"));
        for item in [
            "count=5",
            "text_decorations=false",
            "country=ALL",
            "result_filter=web",
        ] {
            assert!(first.contains(item));
        }
        assert!(
            request
                .to_lowercase()
                .contains("x-subscription-token: mock-key")
        );
        let hits = result.unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].title, "Rust & C++");
        assert_eq!(hits[0].snippet, "Satu dua.");
        assert_eq!(hits[0].date.as_deref(), Some("2026-01-01"));
        assert_eq!(hits[1].date.as_deref(), Some("2 jam lalu"));
    }

    #[tokio::test]
    async fn distinguishes_empty_results_from_errors_and_bounds_the_response() {
        use SearchError::*;
        assert_eq!(mock(200, r#"{"type":"search"}"#).await.1, Ok(vec![]));
        for (status, body, error) in [
            (401, "", Unauthorized),
            (
                400,
                r#"{"error":{"code":"OPTION_NOT_IN_PLAN"}}"#,
                Unauthorized,
            ),
            (400, r#"{"error":{"code":"CREDIT_EXHAUSTED"}}"#, RateLimited),
            (
                422,
                r#"{"error":{"code":"SUBSCRIPTION_TOKEN_INVALID"}}"#,
                Unauthorized,
            ),
            (422, r#"{"error":{"code":"VALIDATION"}}"#, InvalidQuery),
            (429, "", RateLimited),
            (503, "", Unavailable),
            (200, "{", Unavailable),
        ] {
            assert_eq!(mock(status, body).await.1, Err(error));
        }
        let oversized = format!(r#"{{"type":"search","extra":"{}"}}"#, "x".repeat(MAX_BYTES));
        assert_eq!(mock(200, &oversized).await.1, Err(Unavailable));
    }

    #[test]
    fn bounds_result_count_and_text_by_characters() {
        let rows = (0..9)
            .map(|i| {
                json!({
                    "url": format!("https://example.com/{i}"),
                    "title": "📝".repeat(200), "description": "🍉".repeat(601)
                })
            })
            .collect::<Vec<_>>();
        let hits = parse_hits(&json!({"web":{"results":rows}})).unwrap();
        assert_eq!(hits.len(), 5);
        assert_eq!(hits[0].title.chars().count(), 180);
        assert_eq!(hits[0].snippet.chars().count(), 600);
    }
}
