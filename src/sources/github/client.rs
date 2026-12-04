use std::{collections::BTreeMap, fmt, path::PathBuf, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
};

const STDOUT_LIMIT: usize = 16 * 1024 * 1024;
const STDERR_LIMIT: usize = 64 * 1024;

#[derive(Clone, Debug)]
pub struct GhClient {
    executable: PathBuf,
    timeout: Duration,
}

impl Default for GhClient {
    fn default() -> Self {
        Self {
            executable: "gh".into(),
            timeout: Duration::from_secs(30),
        }
    }
}

impl GhClient {
    pub fn with_executable(mut self, executable: PathBuf) -> Self {
        self.executable = executable;
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub async fn get(&self, endpoint: &str, etag: Option<&str>) -> Result<Response, Error> {
        let path = endpoint.split(['?', '#']).next().unwrap();
        if !endpoint.starts_with('/')
            || endpoint.starts_with("//")
            || endpoint
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '{' | '}'))
            || path.split('/').any(|segment| matches!(segment, "." | ".."))
        {
            return Err(Error::InvalidEndpoint);
        }
        if etag.is_some_and(|value| value.chars().any(char::is_control)) {
            return Err(Error::InvalidHeader);
        }

        let mut command = Command::new(&self.executable);
        command.args([
            "api",
            "--hostname",
            "github.com",
            "--method",
            "GET",
            "--include",
            "-H",
            "Accept:application/vnd.github+json",
            "-H",
            "X-GitHub-Api-Version:2022-11-28",
        ]);
        if let Some(etag) = etag {
            command.arg("-H").arg(format!("If-None-Match:{etag}"));
        }
        command
            .arg(endpoint)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_DEBUG", "")
            .env("NO_COLOR", "1")
            .env("GH_PAGER", "cat")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW

        let mut child = command.spawn().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                Error::MissingGh
            } else {
                Error::Transport
            }
        })?;
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let result = tokio::time::timeout(self.timeout, async {
            tokio::try_join!(
                read_bounded(stdout, STDOUT_LIMIT),
                read_bounded(stderr, STDERR_LIMIT),
                async { child.wait().await.map_err(|_| Error::Transport) },
            )
        })
        .await;
        let (stdout, _, status) = match result {
            Ok(Ok(output)) => output,
            failure => {
                // Cancellation of the reads/wait must not leave the process running.
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Err(match failure {
                    Err(_) => Error::Timeout,
                    Ok(Err(error)) => error,
                    Ok(Ok(_)) => unreachable!(),
                });
            }
        };
        match Response::parse(&stdout) {
            Ok(response) => Ok(response),
            Err(_) if !status.success() => Err(Error::Transport),
            Err(error) => Err(error),
        }
    }
}

async fn read_bounded(mut reader: impl AsyncRead + Unpin, limit: usize) -> Result<Vec<u8>, Error> {
    let mut output = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        let count = reader
            .read(&mut buffer)
            .await
            .map_err(|_| Error::Transport)?;
        if count == 0 {
            return Ok(output);
        }
        if count > limit - output.len() {
            return Err(Error::OutputTooLarge);
        }
        output.extend_from_slice(&buffer[..count]);
    }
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
    MissingGh,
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
            Self::MissingGh => "GitHub CLI executable not found",
            Self::Timeout => "GitHub CLI request timed out",
            Self::OutputTooLarge => "GitHub CLI output exceeded its limit",
            Self::InvalidEndpoint => "Invalid GitHub API endpoint",
            Self::InvalidHeader => "Invalid GitHub API header",
            Self::MalformedResponse => "Malformed GitHub API response",
            Self::Transport => "GitHub CLI transport failed",
        })
    }
}

impl std::error::Error for Error {}
