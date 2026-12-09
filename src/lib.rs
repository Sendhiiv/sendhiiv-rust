//! Official Rust SDK for [Sendhiiv](https://sendhiiv.com): send transactional
//! email and SMS, verify one-time codes, and manage suppressions.
//!
//! ```no_run
//! use sendhiiv::{Client, params::SendEmail};
//!
//! # async fn run() -> Result<(), sendhiiv::Error> {
//! let client = Client::new(std::env::var("SENDHIIV_API_KEY").unwrap());
//! let res = client.messages().send(&SendEmail {
//!     from: Some("Acme <hello@yourdomain.com>".into()),
//!     to: vec!["customer@example.com".into()],
//!     subject: Some("Welcome aboard".into()),
//!     html: Some("<p>Your account is ready.</p>".into()),
//!     ..Default::default()
//! }, Some("welcome-42")).await?;
//! println!("{}", res["data"][0]["id"]); // msg_…
//! # Ok(())
//! # }
//! ```
//!
//! Retries: a 429 rate limit is always retried, because it's rejected before
//! anything is queued. A timeout, network error or 5xx is retried only for
//! requests that can't send twice: reads, and SMS and Verify sends (they
//! always carry an idempotency key). Email sends aren't retried on those;
//! pass an idempotency key and retry them yourself.

mod error;
pub mod params;

pub use error::Error;

use serde::Serialize;
use serde_json::Value;
use std::time::Duration;

/// The SDK version, sent in the User-Agent.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The Sendhiiv API.
pub const DEFAULT_BASE_URL: &str = "https://api.sendhiiv.com/api/v1";

/// The result of a call: the API's JSON response.
pub type Result<T = Value> = std::result::Result<T, Error>;

/// Sendhiiv API client. Cheap to clone; reuse one.
#[derive(Clone)]
pub struct Client {
    api_key: String,
    base_url: String,
    max_retries: u32,
    http: reqwest::Client,
    no_sleep: bool,
}

/// Options for a [`Client`].
pub struct ClientBuilder {
    api_key: String,
    base_url: String,
    timeout: Duration,
    max_retries: u32,
    no_sleep: bool,
}

impl ClientBuilder {
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into().trim_end_matches('/').to_string();
        self
    }
    /// Per-request timeout. Default 30 seconds.
    pub fn timeout(mut self, t: Duration) -> Self {
        self.timeout = t;
        self
    }
    /// Retries for retryable requests. Default 2.
    pub fn max_retries(mut self, n: u32) -> Self {
        self.max_retries = n;
        self
    }
    #[doc(hidden)]
    pub fn no_retry_delay(mut self) -> Self {
        self.no_sleep = true;
        self
    }
    pub fn build(self) -> Client {
        assert!(!self.api_key.is_empty(), "sendhiiv: missing API key");
        Client {
            http: reqwest::Client::builder()
                .timeout(self.timeout)
                .user_agent(format!("sendhiiv-rust/{VERSION}"))
                .build()
                .expect("sendhiiv: could not build the HTTP client"),
            api_key: self.api_key,
            base_url: self.base_url,
            max_retries: self.max_retries,
            no_sleep: self.no_sleep,
        }
    }
}

fn encode(segment: &str) -> String {
    let mut out = String::new();
    for b in segment.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// A fresh idempotency key. It only has to be unique, not secret: two
/// hashes of a counter and the clock, keyed by `RandomState`, which the
/// standard library seeds from the OS once per process.
fn generated_key() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::OnceLock;
    use std::time::{SystemTime, UNIX_EPOCH};

    static STATE: OnceLock<RandomState> = OnceLock::new();
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let state = STATE.get_or_init(RandomState::new);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let part = |salt: u64| {
        let mut h = state.build_hasher();
        h.write_u64(salt);
        h.write_u64(n);
        h.write_u128(nanos);
        h.finish()
    };
    format!("sdk_{:016x}{:016x}", part(1), part(2))
}

struct Req<'a> {
    method: reqwest::Method,
    path: String,
    query: &'a [(&'a str, String)],
    body: Option<Value>,
    key: Option<String>,
    retry_safe: bool,
}

impl Client {
    /// A client with the default settings (30s timeout, 2 retries).
    pub fn new(api_key: impl Into<String>) -> Self {
        Self::builder(api_key).build()
    }

    pub fn builder(api_key: impl Into<String>) -> ClientBuilder {
        ClientBuilder {
            api_key: api_key.into(),
            base_url: DEFAULT_BASE_URL.to_string(),
            timeout: Duration::from_secs(30),
            max_retries: 2,
            no_sleep: false,
        }
    }

    pub fn messages(&self) -> Messages<'_> {
        Messages(self)
    }
    pub fn sms(&self) -> Sms<'_> {
        Sms(self)
    }
    pub fn verify(&self) -> Verify<'_> {
        Verify(self)
    }
    pub fn suppressions(&self) -> Suppressions<'_> {
        Suppressions(self)
    }

    fn to_json<T: Serialize>(v: &T) -> Result<Value> {
        serde_json::to_value(v)
            .map_err(|e| Error::Network(format!("could not encode request: {e}")))
    }

    async fn pause(&self, d: Duration) {
        if !self.no_sleep {
            tokio::time::sleep(d).await;
        }
    }

    async fn request(&self, r: Req<'_>) -> Result {
        let url = format!("{}{}", self.base_url, r.path);
        let mut attempt: u32 = 0;
        loop {
            let mut rb = self
                .http
                .request(r.method.clone(), &url)
                .bearer_auth(&self.api_key)
                .header("Accept", "application/json");
            if !r.query.is_empty() {
                rb = rb.query(r.query);
            }
            if let Some(k) = &r.key {
                rb = rb.header("Idempotency-Key", k);
            }
            if let Some(b) = &r.body {
                rb = rb.json(b);
            }

            let res = match rb.send().await {
                Ok(res) => res,
                Err(e) => {
                    if r.retry_safe && attempt < self.max_retries {
                        self.pause(retry_delay(None, attempt)).await;
                        attempt += 1;
                        continue;
                    }
                    let msg = if e.is_timeout() {
                        "request timed out".to_string()
                    } else {
                        format!("network error: {e}")
                    };
                    return Err(Error::Network(msg));
                }
            };

            let status = res.status().as_u16();
            let retry_after = res
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let text = res.text().await.unwrap_or_default();
            let data: Option<Value> = serde_json::from_str::<Value>(&text)
                .ok()
                .filter(|v| v.is_object());

            if (200..300).contains(&status) {
                return Ok(data.unwrap_or_else(|| Value::Object(Default::default())));
            }

            let retryable = status == 429 || (r.retry_safe && status >= 500);
            if retryable && attempt < self.max_retries {
                self.pause(retry_delay(retry_after.as_deref(), attempt))
                    .await;
                attempt += 1;
                continue;
            }

            // Most errors say why in "error"; plan and quota errors use "msg".
            let pick = |k: &str| {
                data.as_ref()
                    .and_then(|d| d.get(k))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            };
            let message = pick("error")
                .or_else(|| pick("msg"))
                .unwrap_or_else(|| format!("Sendhiiv API error (HTTP {status})"));
            return Err(Error::Api {
                status,
                code: pick("code"),
                message,
                body: data,
            });
        }
    }
}

fn retry_delay(retry_after: Option<&str>, attempt: u32) -> Duration {
    if let Some(s) = retry_after
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|s| *s > 0.0)
    {
        return Duration::from_secs_f64(s);
    }
    Duration::from_secs(2u64.saturating_pow(attempt).min(10))
}

/// Transactional email.
pub struct Messages<'a>(&'a Client);

impl Messages<'_> {
    /// Sends an email. Pass an idempotency key to make a retry safe; without
    /// one, a timeout or 5xx isn't retried, because the message may already
    /// have been accepted.
    pub async fn send(&self, params: &params::SendEmail, idempotency_key: Option<&str>) -> Result {
        let body = Client::to_json(params)?;
        self.0
            .request(Req {
                method: reqwest::Method::POST,
                path: "/messages".into(),
                query: &[],
                body: Some(body),
                key: idempotency_key.map(str::to_string),
                retry_safe: false,
            })
            .await
    }

    /// One message's current status.
    pub async fn get(&self, id: &str) -> Result {
        self.0
            .request(Req {
                method: reqwest::Method::GET,
                path: format!("/messages/{}", encode(id)),
                query: &[],
                body: None,
                key: None,
                retry_safe: true,
            })
            .await
    }
}

/// SMS sending, delivery status and balance.
pub struct Sms<'a>(&'a Client);

impl Sms<'_> {
    /// Sends one SMS to 1–1,000 numbers. Always carries an idempotency key
    /// (generated unless you pass one), so retries never text anyone twice.
    pub async fn send(&self, params: &params::SendSms, idempotency_key: Option<&str>) -> Result {
        let body = Client::to_json(params)?;
        let key = idempotency_key
            .map(str::to_string)
            .unwrap_or_else(generated_key);
        self.0
            .request(Req {
                method: reqwest::Method::POST,
                path: "/sms/messages".into(),
                query: &[],
                body: Some(body),
                key: Some(key),
                retry_safe: true,
            })
            .await
    }

    pub async fn get(&self, id: &str) -> Result {
        self.0
            .request(Req {
                method: reqwest::Method::GET,
                path: format!("/sms/messages/{}", encode(id)),
                query: &[],
                body: None,
                key: None,
                retry_safe: true,
            })
            .await
    }

    /// One page of SMS, newest first. Filters such as `("status", "failed")`,
    /// `("batch_id", …)`, `("cursor", …)`.
    pub async fn list(&self, filters: &[(&str, String)]) -> Result {
        self.0
            .request(Req {
                method: reqwest::Method::GET,
                path: "/sms/messages".into(),
                query: filters,
                body: None,
                key: None,
                retry_safe: true,
            })
            .await
    }

    /// Every SMS matching the filters, fetching pages as it goes.
    pub async fn list_all(&self, filters: &[(&str, String)]) -> Result<Vec<Value>> {
        let mut out = Vec::new();
        let mut q: Vec<(&str, String)> = filters
            .iter()
            .filter(|(k, _)| *k != "cursor")
            .cloned()
            .collect();
        loop {
            let page = self.list(&q).await?;
            if let Some(items) = page.get("data").and_then(Value::as_array) {
                out.extend(items.iter().cloned());
            }
            let more = page
                .get("has_more")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let next = page
                .get("next_cursor")
                .and_then(Value::as_str)
                .unwrap_or("");
            if !more || next.is_empty() {
                return Ok(out);
            }
            q.retain(|(k, _)| *k != "cursor");
            q.push(("cursor", next.to_string()));
        }
    }

    /// Balance, price per page and today's limit.
    pub async fn balance(&self) -> Result {
        self.0
            .request(Req {
                method: reqwest::Method::GET,
                path: "/sms/balance".into(),
                query: &[],
                body: None,
                key: None,
                retry_safe: true,
            })
            .await
    }
}

/// One-time codes.
pub struct Verify<'a>(&'a Client);

impl Verify<'_> {
    /// Texts a one-time code. Always carries an idempotency key, so a retry
    /// never sends a second code.
    pub async fn send(
        &self,
        params: &params::StartVerification,
        idempotency_key: Option<&str>,
    ) -> Result {
        let body = Client::to_json(params)?;
        let key = idempotency_key
            .map(str::to_string)
            .unwrap_or_else(generated_key);
        self.0
            .request(Req {
                method: reqwest::Method::POST,
                path: "/verify".into(),
                query: &[],
                body: Some(body),
                key: Some(key),
                retry_safe: true,
            })
            .await
    }

    /// Checks the code the user typed. Never retried automatically: a retry
    /// would use up one of the user's attempts.
    pub async fn check(&self, params: &params::CheckVerification) -> Result {
        let body = Client::to_json(params)?;
        self.0
            .request(Req {
                method: reqwest::Method::POST,
                path: "/verify/check".into(),
                query: &[],
                body: Some(body),
                key: None,
                retry_safe: false,
            })
            .await
    }

    pub async fn get(&self, id: &str) -> Result {
        self.0
            .request(Req {
                method: reqwest::Method::GET,
                path: format!("/verify/{}", encode(id)),
                query: &[],
                body: None,
                key: None,
                retry_safe: true,
            })
            .await
    }

    pub async fn cancel(&self, id: &str) -> Result {
        self.0
            .request(Req {
                method: reqwest::Method::POST,
                path: format!("/verify/{}/cancel", encode(id)),
                query: &[],
                body: None,
                key: None,
                retry_safe: true,
            })
            .await
    }
}

/// Addresses this account won't send to.
pub struct Suppressions<'a>(&'a Client);

impl Suppressions<'_> {
    pub async fn list(&self, filters: &[(&str, String)]) -> Result {
        self.0
            .request(Req {
                method: reqwest::Method::GET,
                path: "/suppressions".into(),
                query: filters,
                body: None,
                key: None,
                retry_safe: true,
            })
            .await
    }

    pub async fn add(&self, params: &params::AddSuppression) -> Result {
        let body = Client::to_json(params)?;
        self.0
            .request(Req {
                method: reqwest::Method::POST,
                path: "/suppressions".into(),
                query: &[],
                body: Some(body),
                key: None,
                retry_safe: false,
            })
            .await
    }

    /// Only manual and invalid entries can be removed.
    pub async fn remove(&self, email: &str) -> Result {
        self.0
            .request(Req {
                method: reqwest::Method::DELETE,
                path: format!("/suppressions/{}", encode(email)),
                query: &[],
                body: None,
                key: None,
                retry_safe: false,
            })
            .await
    }

    /// Bulk import, e.g. a SendGrid export.
    pub async fn import(&self, params: &params::ImportSuppressions) -> Result {
        let body = Client::to_json(params)?;
        self.0
            .request(Req {
                method: reqwest::Method::POST,
                path: "/suppressions/import".into(),
                query: &[],
                body: Some(body),
                key: None,
                retry_safe: false,
            })
            .await
    }
}
