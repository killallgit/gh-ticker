#[path = "src/source_fingerprint.rs"]
mod source_fingerprint;

fn main() {
    let root = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let identity = source_fingerprint::fingerprint(&root)
        .expect("required source fingerprint inputs must be readable");
    for path in identity.watched {
        println!("cargo:rerun-if-changed={path}");
    }
    println!(
        "cargo:rustc-env=GH_TICKER_SOURCE_SHA256={}",
        identity.sha256
    );
    for name in ["TARGET", "PROFILE", "OPT_LEVEL", "DEBUG"] {
        println!(
            "cargo:rustc-env=GH_TICKER_BUILD_{name}={}",
            std::env::var(name).unwrap()
        );
    }
}
