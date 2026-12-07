#[path = "../src/source_fingerprint.rs"]
mod source_fingerprint;

use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

struct SourceTree(PathBuf);

impl SourceTree {
    fn new(reverse: bool) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "gh-ticker-source-identity-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let tree = Self(root);
        let mut inputs = vec![
            ("Cargo.toml", "manifest"),
            ("Cargo.lock", "lock"),
            ("build.rs", "build"),
            ("src/main.rs", "main"),
            ("src/nested/lib.rs", "library"),
            ("src/source_fingerprint.rs", "helper"),
            ("assets/nested/icon.svg", "icon"),
            ("fixtures/nested/events.json", "events"),
        ];
        if reverse {
            inputs.reverse();
        }
        for (name, contents) in inputs {
            tree.put(name, contents);
        }
        tree
    }

    fn put(&self, name: &str, contents: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn digest(&self) -> String {
        source_fingerprint::fingerprint(&self.0).unwrap().sha256
    }
}

impl Drop for SourceTree {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn relocation_creation_order_and_repeated_reads_are_deterministic_without_git() {
    let first = SourceTree::new(false);
    let second = SourceTree::new(true);
    assert_ne!(first.0, second.0);
    assert_eq!(first.digest(), second.digest());
    assert_eq!(first.digest(), first.digest());
    let original = first.digest();
    // Rewriting identical bytes also changes file metadata without changing identity.
    first.put("src/main.rs", "main");
    assert_eq!(first.digest(), original);
    first.put(".git/HEAD", "unrelated git metadata");
    first.put("docs/guide.md", "unrelated documentation");
    first.put("README.md", "unrelated readme");
    first.put("src/notes.txt", "not Rust");
    first.put("target/build-output", "unrelated output");
    assert_eq!(first.digest(), original);
}

#[test]
fn every_required_file_class_and_recursive_embedded_input_affects_identity() {
    let tree = SourceTree::new(false);
    let original = tree.digest();
    for (name, contents) in [
        ("Cargo.toml", "manifest"),
        ("Cargo.lock", "lock"),
        ("build.rs", "build"),
        ("src/main.rs", "main"),
        ("src/nested/lib.rs", "library"),
        ("src/source_fingerprint.rs", "helper"),
        ("assets/nested/icon.svg", "icon"),
        ("fixtures/nested/events.json", "events"),
    ] {
        tree.put(name, &format!("{contents} changed"));
        assert_ne!(tree.digest(), original, "{name} must be covered");
        tree.put(name, contents);
        assert_eq!(tree.digest(), original);
    }
}

#[test]
fn names_additions_and_deletions_affect_identity_and_directories_are_watched() {
    let tree = SourceTree::new(false);
    let original = tree.digest();
    for name in [
        "src/new/deep.rs",
        "assets/new/deep.svg",
        "fixtures/new/deep.json",
    ] {
        tree.put(name, "new bytes");
        assert_ne!(tree.digest(), original);
        fs::remove_file(tree.0.join(name)).unwrap();
        assert_eq!(tree.digest(), original);
    }
    fs::rename(tree.0.join("src/main.rs"), tree.0.join("src/renamed.rs")).unwrap();
    assert_ne!(tree.digest(), original);
    fs::rename(tree.0.join("src/renamed.rs"), tree.0.join("src/main.rs")).unwrap();
    assert_eq!(tree.digest(), original);
    let fingerprint = source_fingerprint::fingerprint(&tree.0).unwrap();
    for path in [
        "src",
        "src/nested",
        "src/new",
        "assets",
        "assets/nested",
        "fixtures",
        "fixtures/nested",
        "Cargo.toml",
        "Cargo.lock",
        "build.rs",
        "src/main.rs",
    ] {
        assert!(
            fingerprint.watched.iter().any(|watched| watched == path),
            "{path}"
        );
    }
    assert!(fingerprint.watched.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn missing_required_inputs_fail_instead_of_producing_partial_identity() {
    for name in [
        "Cargo.toml",
        "Cargo.lock",
        "build.rs",
        "src",
        "assets",
        "fixtures",
    ] {
        let tree = SourceTree::new(false);
        let path = tree.0.join(name);
        if path.is_dir() {
            fs::remove_dir_all(path).unwrap();
        } else {
            fs::remove_file(path).unwrap();
        }
        assert!(source_fingerprint::fingerprint(&tree.0).is_err(), "{name}");
    }
}

#[cfg(unix)]
#[test]
fn symlinks_cannot_silently_add_external_machine_specific_inputs() {
    let tree = SourceTree::new(false);
    std::os::unix::fs::symlink("../../Cargo.toml", tree.0.join("assets/nested/link")).unwrap();
    assert!(source_fingerprint::fingerprint(&tree.0).is_err());
}
