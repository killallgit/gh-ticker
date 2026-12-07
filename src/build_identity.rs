//! Compile-time diagnostic identity. No runtime source checkout or Git access.

/// Shared by the CLI and the scrollable Debug details.
/// The source fingerprint is not a binary checksum or a reproducibility claim.
pub fn description() -> String {
    format!(
        "gh-ticker {}\nSource fingerprint schema-v1 · SHA-256: {}\nBuild: {} · target: {} · opt-level: {} · debug-info: {}\nSource inputs only; not a binary checksum or a reproducibility claim.",
        env!("CARGO_PKG_VERSION"),
        env!("GH_TICKER_SOURCE_SHA256"),
        env!("GH_TICKER_BUILD_PROFILE"),
        env!("GH_TICKER_BUILD_TARGET"),
        env!("GH_TICKER_BUILD_OPT_LEVEL"),
        env!("GH_TICKER_BUILD_DEBUG"),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn identity_is_compile_time_and_explicit_about_its_limits() {
        let identity = super::description();
        let digest = env!("GH_TICKER_SOURCE_SHA256");
        assert_eq!(digest.len(), 64);
        assert!(digest.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert!(identity.starts_with(concat!("gh-ticker ", env!("CARGO_PKG_VERSION"))));
        assert!(identity.contains("Source fingerprint schema-v1"));
        assert!(identity.contains("not a binary checksum or a reproducibility claim"));
        assert!(!identity.contains(env!("CARGO_MANIFEST_DIR")));
    }
}
