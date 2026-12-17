//! One gate for every `api.github.com` read.
//!
//! Anonymous GitHub API calls are limited to 60 per hour **per IP**, shared by every
//! process on the machine — a launcher that checks five runners, the mod catalog and its
//! own updates burns that in a few clicks. Three things keep it far below the limit:
//!
//! * an optional token from Settings (`Authorization: Bearer …`), which raises the budget
//!   to 5 000 per hour for that user;
//! * a small in-memory cache with a TTL, so opening the app twice makes no request at all;
//! * `ETag` revalidation, because GitHub does not charge a 304 Not Modified against the
//!   rate limit.
//!
//! A rate-limited (or offline) call falls back to the cached body when one exists, so the
//! UI keeps showing the last known releases instead of an error.
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Fresh enough to answer without asking GitHub again.
const TTL: Duration = Duration::from_secs(600);
const USER_AGENT: &str = concat!("LarpLauncher/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, PartialEq)]
pub enum GhError {
    /// 404 — no such repository (or no releases).
    NotFound,
    /// 403/429 with the remaining budget at zero.
    RateLimited { reset_in_min: Option<u64> },
    Http(u16),
    Network(String),
}

impl GhError {
    pub fn message(&self) -> String {
        match self {
            GhError::NotFound => "the repository was not found (or it has no releases)".to_string(),
            GhError::RateLimited { reset_in_min } => {
                let when = match reset_in_min {
                    Some(minutes) => format!("it resets in about {minutes} min"),
                    None => "it resets within the hour".to_string(),
                };
                format!(
                    "GitHub's anonymous rate limit is used up ({when}). Add a token in Settings → Advanced to raise 60/hour to 5 000/hour."
                )
            }
            GhError::Http(status) => format!("GitHub returned HTTP {status}"),
            GhError::Network(reason) => format!("could not reach GitHub: {reason}"),
        }
    }
}

struct Cached {
    body: String,
    etag: Option<String>,
    at: Instant,
}

/// The shared cache behind every GitHub read in the app (one per `AppState`).
pub struct Github {
    cache: Mutex<HashMap<String, Cached>>,
    ttl: Duration,
}

impl Default for Github {
    fn default() -> Self {
        Self {
            cache: Mutex::new(HashMap::new()),
            ttl: TTL,
        }
    }
}

impl Github {
    pub fn new() -> Self {
        Self::default()
    }

    /// Tests use a zero TTL to force the revalidation path.
    #[cfg(test)]
    fn with_ttl(ttl: Duration) -> Self {
        Self {
            cache: Mutex::new(HashMap::new()),
            ttl,
        }
    }

    /// A JSON document from `url`, cached and revalidated. `token` is the user's
    /// optional personal access token; without one the call is anonymous.
    pub async fn get_json(
        &self,
        client: &reqwest::Client,
        url: &str,
        token: Option<&str>,
    ) -> Result<String, GhError> {
        let cached = self
            .cache
            .lock()
            .unwrap()
            .get(url)
            .map(|entry| (entry.body.clone(), entry.etag.clone(), entry.at));

        if let Some((body, _, at)) = &cached {
            if at.elapsed() < self.ttl {
                return Ok(body.clone());
            }
        }

        let mut request = client
            .get(url)
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", USER_AGENT);
        if let Some(token) = token.map(str::trim).filter(|token| !token.is_empty()) {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        if let Some((_, Some(etag), _)) = &cached {
            request = request.header("If-None-Match", etag);
        }

        let response = match request.send().await {
            Ok(response) => response,
            // Offline: the last known list beats an error.
            Err(error) => match cached {
                Some((body, _, _)) => return Ok(body),
                None => return Err(GhError::Network(error.to_string())),
            },
        };

        let status = response.status().as_u16();
        let etag = header(&response, "etag");
        let reset = header(&response, "x-ratelimit-reset");

        match status {
            // Revalidation is free: refresh the timestamp and answer from cache.
            304 => {
                let body = cached.ok_or(GhError::Http(304))?.0;
                self.store(url, body.clone(), etag);
                Ok(body)
            }
            200 => {
                let body = response
                    .text()
                    .await
                    .map_err(|error| GhError::Network(error.to_string()))?;
                self.store(url, body.clone(), etag);
                Ok(body)
            }
            403 | 429 => {
                let exhausted = header(&response, "x-ratelimit-remaining")
                    .map(|left| left.trim() == "0")
                    .unwrap_or(true);
                if !exhausted {
                    // Secondary limit (abuse detection): same advice, no reset clock.
                    return Err(GhError::Http(status));
                }
                match cached {
                    Some((body, _, _)) => Ok(body),
                    None => Err(GhError::RateLimited {
                        reset_in_min: reset_in_min(reset.as_deref()),
                    }),
                }
            }
            404 => Err(GhError::NotFound),
            other if other >= 500 => match cached {
                Some((body, _, _)) => Ok(body),
                None => Err(GhError::Http(other)),
            },
            other => Err(GhError::Http(other)),
        }
    }

    fn store(&self, url: &str, body: String, etag: Option<String>) {
        self.cache.lock().unwrap().insert(
            url.to_string(),
            Cached {
                body,
                etag,
                at: Instant::now(),
            },
        );
    }
}

fn header(response: &reqwest::Response, name: &str) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
}

/// Minutes until `x-ratelimit-reset` (epoch seconds), for the human message.
fn reset_in_min(reset: Option<&str>) -> Option<u64> {
    let reset: u64 = reset?.trim().parse().ok()?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if reset <= now {
        return Some(0);
    }
    Some((reset - now + 59) / 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn the_rate_limit_message_says_how_long_and_how_to_raise_it() {
        let message = GhError::RateLimited {
            reset_in_min: Some(7),
        }
        .message();
        assert!(message.contains("7 min"), "{message}");
        assert!(message.contains("Settings"), "{message}");
    }

    #[test]
    fn a_reset_rounds_up_to_whole_minutes() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert_eq!(reset_in_min(Some(&(now + 1).to_string())), Some(1));
        assert_eq!(reset_in_min(Some(&(now + 90).to_string())), Some(2));
        assert_eq!(reset_in_min(Some(&(now - 5).to_string())), Some(0));
        assert_eq!(reset_in_min(Some("nonsense")), None);
        assert_eq!(reset_in_min(None), None);
    }

    #[test]
    fn the_user_agent_is_the_app_version() {
        assert!(USER_AGENT.starts_with("LarpLauncher/"));
    }

    /// A one-shot HTTP server: replies with each scripted response in order and
    /// counts the requests that reached it.
    fn scripted(responses: Vec<String>) -> (String, Arc<AtomicUsize>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        std::thread::spawn(move || {
            for response in responses {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut buffer = [0u8; 8192];
                let _ = std::io::Read::read(&mut stream, &mut buffer);
                seen.fetch_add(1, Ordering::SeqCst);
                let _ = std::io::Write::write_all(&mut stream, response.as_bytes());
            }
        });
        (format!("http://{address}/releases"), count)
    }

    fn ok(body: &str, etag: Option<&str>) -> String {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{}\r\n{}",
            body.len(),
            etag.map(|tag| format!("ETag: {tag}\r\n")).unwrap_or_default(),
            body
        )
    }

    fn not_modified() -> String {
        "HTTP/1.1 304 Not Modified\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n".to_string()
    }

    fn rate_limited() -> String {
        let reset = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 120;
        format!(
            "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nx-ratelimit-remaining: 0\r\nx-ratelimit-reset: {reset}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        )
    }

    fn client() -> reqwest::Client {
        reqwest::Client::builder().build().unwrap()
    }

    #[tokio::test]
    async fn a_second_read_inside_the_ttl_never_reaches_the_network() {
        let (url, requests) = scripted(vec![ok(r#"["v1"]"#, Some("\"a\""))]);
        let github = Github::new();
        assert_eq!(github.get_json(&client(), &url, None).await.unwrap(), r#"["v1"]"#);
        assert_eq!(github.get_json(&client(), &url, None).await.unwrap(), r#"["v1"]"#);
        assert_eq!(requests.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_stale_read_revalidates_and_a_304_is_free() {
        let (url, requests) = scripted(vec![
            ok(r#"["v1"]"#, Some("\"a\"")),
            not_modified(),
        ]);
        let github = Github::with_ttl(Duration::ZERO);
        assert_eq!(github.get_json(&client(), &url, None).await.unwrap(), r#"["v1"]"#);
        // Same body from cache, but the request carried If-None-Match and got 304.
        assert_eq!(github.get_json(&client(), &url, None).await.unwrap(), r#"["v1"]"#);
        assert_eq!(requests.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_rate_limited_read_without_a_cached_copy_is_a_typed_error() {
        let (url, _) = scripted(vec![rate_limited()]);
        let github = Github::new();
        let error = github.get_json(&client(), &url, None).await.unwrap_err();
        assert!(
            matches!(error, GhError::RateLimited { reset_in_min: Some(_) }),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_rate_limited_read_with_a_cached_copy_keeps_the_last_list() {
        let (url, _) = scripted(vec![ok(r#"["v1"]"#, Some("\"a\"")), rate_limited()]);
        let github = Github::with_ttl(Duration::ZERO);
        assert_eq!(github.get_json(&client(), &url, None).await.unwrap(), r#"["v1"]"#);
        // The quota is gone, but the UI keeps showing what it already knew.
        assert_eq!(github.get_json(&client(), &url, None).await.unwrap(), r#"["v1"]"#);
    }
}
