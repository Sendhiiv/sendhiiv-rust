use std::fmt;

/// A failed request.
///
/// ```no_run
/// # async fn run(client: sendhiiv::Client) {
/// match client.messages().send(&Default::default(), None).await {
///     Err(sendhiiv::Error::Api { status, code, message, .. }) => eprintln!("{status} {code:?} {message}"),
///     Err(e) => eprintln!("{e}"),
///     Ok(res) => println!("{}", res["data"][0]["id"]),
/// }
/// # }
/// ```
#[derive(Debug)]
pub enum Error {
    /// The API answered with an error status.
    Api {
        /// HTTP status, e.g. 400, 402, 429.
        status: u16,
        /// Machine-readable code, e.g. `CONTENT_COMPLIANCE_BLOCKED`.
        code: Option<String>,
        /// What went wrong.
        message: String,
        /// The parsed JSON body, when there was one.
        body: Option<serde_json::Value>,
    },
    /// No response at all: the connection failed or timed out.
    Network(String),
}

impl Error {
    /// HTTP status, or 0 for a network error or timeout.
    pub fn status(&self) -> u16 {
        match self {
            Error::Api { status, .. } => *status,
            Error::Network(_) => 0,
        }
    }

    /// The machine-readable code, if any.
    pub fn code(&self) -> Option<&str> {
        match self {
            Error::Api { code, .. } => code.as_deref(),
            Error::Network(_) => None,
        }
    }

    /// The compliance object when content was blocked.
    pub fn compliance(&self) -> Option<&serde_json::Value> {
        match self {
            Error::Api { body: Some(b), .. } => b.get("compliance").filter(|c| c.is_object()),
            _ => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Api {
                status,
                code: Some(c),
                message,
                ..
            } => write!(f, "sendhiiv: {message} (HTTP {status}, {c})"),
            Error::Api {
                status, message, ..
            } => write!(f, "sendhiiv: {message} (HTTP {status})"),
            Error::Network(m) => write!(f, "sendhiiv: {m}"),
        }
    }
}

impl std::error::Error for Error {}
