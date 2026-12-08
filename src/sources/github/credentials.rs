//! Credentials never enter preferences, archives, command arguments or diagnostics.
use super::client::{Error, GithubClient, Token};
use std::io::{self, Read};

const SERVICE: &str = "dev.killallgit.gh-ticker";
const ACCOUNT: &str = "github.com";

fn entry() -> Result<keyring::Entry, Error> {
    keyring::Entry::new(SERVICE, ACCOUNT).map_err(|_| Error::CredentialStore)
}

pub fn load_client() -> Result<GithubClient, Error> {
    let value = match std::env::var("GH_TICKER_TOKEN") {
        Ok(value) => value,
        Err(std::env::VarError::NotUnicode(_)) => return Err(Error::InvalidToken),
        Err(std::env::VarError::NotPresent) => entry()?.get_password().map_err(|e| {
            if matches!(e, keyring::Error::NoEntry) {
                Error::MissingToken
            } else {
                Error::CredentialStore
            }
        })?,
    };
    GithubClient::new(Token::parse(&value)?)
}

/// Explicit one-time import only. Read stdin, not argv; never echo input/errors.
/// No gh command is embedded in this application.
pub fn import_stdin() -> Result<(), Error> {
    let value = parse_import(io::stdin())?;
    entry()?
        .set_password(&value)
        .map_err(|_| Error::CredentialStore)
}

fn parse_import(input: impl Read) -> Result<String, Error> {
    let mut value = String::new();
    input
        .take(4098)
        .read_to_string(&mut value)
        .map_err(|_| Error::InvalidToken)?;
    if value.ends_with('\n') {
        value.pop();
        if value.ends_with('\r') {
            value.pop();
        }
    }
    Token::parse(&value)?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stdin_import_is_bounded_and_accepts_only_one_optional_line_ending() {
        for input in ["fixture_token", "fixture_token\n", "fixture_token\r\n"] {
            assert_eq!(parse_import(input.as_bytes()).unwrap(), "fixture_token");
        }
        for input in [
            "",
            "\n",
            "secret\n\n",
            "secret\r",
            "secret with space",
            "secret\nother",
            &"a".repeat(4097),
            &"a".repeat(8192),
        ] {
            assert_eq!(
                parse_import(input.as_bytes()).unwrap_err(),
                Error::InvalidToken
            );
        }
        assert_eq!(parse_import(&b"\xff"[..]).unwrap_err(), Error::InvalidToken);
    }
}
