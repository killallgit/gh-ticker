use reqwest::{
    header::{AUTHORIZATION, HeaderMap, HeaderValue},
    redirect::Policy,
};
use std::{collections::BTreeMap, fmt, time::Duration};

const BODY_LIMIT: usize = 16 * 1024 * 1024;

/// Parsed once at the credential boundary. Debug never exposes the credential.
#[derive(Clone)]
pub struct Token(HeaderValue);
impl Token {
    pub fn parse(value: &str) -> Result<Self, Error> {
        if value.is_empty()
            || value.len() > 4096
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(Error::InvalidToken);
        }
        let mut header =
            HeaderValue::from_str(&format!("Bearer {value}")).map_err(|_| Error::InvalidToken)?;
        header.set_sensitive(true);
        Ok(Self(header))
    }
}
impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token([redacted])")
    }
}

#[derive(Clone)]
pub struct GithubClient {
    http: reqwest::Client,
    token: Token,
    origin: String,
}
impl fmt::Debug for GithubClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Do not expose even incidental client/proxy configuration in diagnostics.
        f.debug_struct("GithubClient")
            .field("origin", &self.origin)
            .finish_non_exhaustive()
    }
}
impl GithubClient {
    pub fn new(token: Token) -> Result<Self, Error> {
        let http = reqwest::Client::builder()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(30))
            .user_agent(concat!("gh-ticker/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| Error::Transport)?;
        Ok(Self {
            http,
            token,
            origin: "https://api.github.com".into(),
        })
    }

    /// Explicit development-fixture capability, never selected by production env.
    /// No user token, DNS, proxy or redirect can escape this loopback origin.
    #[cfg(debug_assertions)]
    pub fn loopback_fixture(address: std::net::SocketAddr) -> Result<Self, Error> {
        if !address.ip().is_loopback() || address.port() == 0 {
            return Err(Error::InvalidEndpoint);
        }
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(30))
            .user_agent(concat!("gh-ticker/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| Error::Transport)?;
        Ok(Self {
            http,
            token: Token::parse("fixture_token")?,
            origin: format!("http://{address}"),
        })
    }

    pub async fn get(&self, endpoint: &str, etag: Option<&str>) -> Result<Response, Error> {
        validate_endpoint(endpoint)?;
        if etag.is_some_and(|value| value.chars().any(char::is_control)) {
            return Err(Error::InvalidHeader);
        }
        let mut request = self.http.get(format!("{}{endpoint}", self.origin));
        if let Some(etag) = etag {
            request = request.header("If-None-Match", etag);
        }
        self.send(request).await
    }

    pub async fn graphql(&self, query: &str) -> Result<Response, Error> {
        self.send(
            self.http
                .post(format!("{}/graphql", self.origin))
                .json(&serde_json::json!({"query": query})),
        )
        .await
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Result<Response, Error> {
        let mut response = request
            .header(AUTHORIZATION, self.token.0.clone())
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .send()
            .await
            .map_err(transport_error)?;
        let status = response.status().as_u16();
        let headers = response_headers(response.headers());
        if response
            .content_length()
            .is_some_and(|n| n > BODY_LIMIT as u64)
        {
            return Err(Error::OutputTooLarge);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
            if chunk.len() > BODY_LIMIT - body.len() {
                return Err(Error::OutputTooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(Response {
            status,
            headers,
            body,
        })
    }

    #[cfg(test)]
    #[allow(dead_code)] // Also compiled in lib tests; used by the path-included transport suite.
    pub(crate) fn for_test(origin: String, timeout: Duration) -> Self {
        let mut client = Self::new(Token::parse("fixture_token").unwrap()).unwrap();
        client.origin = origin;
        client.http = reqwest::Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(timeout)
            .build()
            .unwrap();
        client
    }
}
fn transport_error(error: reqwest::Error) -> Error {
    if error.is_timeout() {
        Error::Timeout
    } else {
        Error::Transport
    }
}
fn response_headers(headers: &HeaderMap) -> BTreeMap<String, String> {
    headers
        .iter()
        .filter_map(|(key, value)| {
            value
                .to_str()
                .ok()
                .map(|v| (key.as_str().to_owned(), v.to_owned()))
        })
        .collect()
}
fn validate_endpoint(endpoint: &str) -> Result<(), Error> {
    let path = endpoint.split(['?', '#']).next().unwrap();
    if !endpoint.starts_with('/')
        || endpoint.starts_with("//")
        || endpoint.chars().any(|c| {
            c.is_control() || c.is_whitespace() || matches!(c, '{' | '}' | '\\' | '#' | '%')
        })
        || path.split('/').any(|segment| matches!(segment, "." | ".."))
    {
        return Err(Error::InvalidEndpoint);
    }
    Ok(())
}

#[derive(Clone)]
pub struct Response {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

impl fmt::Debug for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Response")
            .field("status", &self.status)
            .field("body_bytes", &self.body.len())
            .finish_non_exhaustive()
    }
}

impl Response {
    pub fn parse(mut bytes: &[u8]) -> Result<Self, Error> {
        let status_line = header_line(&mut bytes)?;
        let (version, rest) = status_line
            .split_once(' ')
            .ok_or(Error::MalformedResponse)?;
        if !matches!(
            version,
            "HTTP/1.0" | "HTTP/1.1" | "HTTP/2" | "HTTP/2.0" | "HTTP/3" | "HTTP/3.0"
        ) {
            return Err(Error::MalformedResponse);
        }
        let code = rest.split(' ').next().unwrap();
        if code.len() != 3 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(Error::MalformedResponse);
        }
        let status = code.parse::<u16>().map_err(|_| Error::MalformedResponse)?;
        if !(100..=599).contains(&status) {
            return Err(Error::MalformedResponse);
        }
        let mut headers = BTreeMap::new();
        loop {
            let line = header_line(&mut bytes)?;
            if line.is_empty() {
                break;
            }
            let (name, value) = line.split_once(':').ok_or(Error::MalformedResponse)?;
            if name.is_empty()
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
            {
                return Err(Error::MalformedResponse);
            }
            headers.insert(
                name.to_ascii_lowercase(),
                value.trim_matches([' ', '\t']).to_owned(),
            );
        }
        Ok(Self {
            status,
            headers,
            body: bytes.to_vec(),
        })
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }
}

fn header_line<'a>(bytes: &mut &'a [u8]) -> Result<&'a str, Error> {
    let end = bytes
        .iter()
        .position(|&byte| byte == b'\n')
        .ok_or(Error::MalformedResponse)?;
    let line = bytes[..end].strip_suffix(b"\r").unwrap_or(&bytes[..end]);
    *bytes = &bytes[end + 1..];
    let line = std::str::from_utf8(line).map_err(|_| Error::MalformedResponse)?;
    if line.chars().any(|c| c.is_control() && c != '\t') {
        return Err(Error::MalformedResponse);
    }
    Ok(line)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    MissingToken,
    InvalidToken,
    CredentialStore,
    Timeout,
    OutputTooLarge,
    InvalidEndpoint,
    InvalidHeader,
    MalformedResponse,
    Transport,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::MissingToken => {
                "No GitHub token configured; import a token or set GH_TICKER_TOKEN"
            }
            Self::InvalidToken => "Invalid GitHub token",
            Self::CredentialStore => "GitHub credential store unavailable",
            Self::Timeout => "GitHub request timed out",
            Self::OutputTooLarge => "GitHub response exceeded its limit",
            Self::InvalidEndpoint => "Invalid GitHub API endpoint",
            Self::InvalidHeader => "Invalid GitHub API header",
            Self::MalformedResponse => "Malformed GitHub API response",
            Self::Transport => "GitHub HTTPS transport failed",
        })
    }
}

impl std::error::Error for Error {}
