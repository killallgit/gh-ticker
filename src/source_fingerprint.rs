//! Schema-v1 source fingerprint inputs and framing, shared with the build script.
//! This identifies selected source inputs, not binary bytes or reproducibility.
use sha2::{Digest, Sha256};
use std::{fs, io, path::Path};

pub struct Fingerprint {
    pub sha256: String,
    /// Files and directories watched by Cargo, including directories for additions/deletions.
    pub watched: Vec<String>,
}

pub fn fingerprint(root: &Path) -> io::Result<Fingerprint> {
    let mut files = vec![
        "Cargo.toml".to_owned(),
        "Cargo.lock".to_owned(),
        "build.rs".to_owned(),
    ];
    let mut watched = Vec::new();
    for (directory, rust_only) in [("src", true), ("assets", false), ("fixtures", false)] {
        collect(root, directory, rust_only, &mut files, &mut watched)?;
    }
    files.sort();
    let mut hash = Sha256::new();
    hash.update(b"gh-ticker source fingerprint schema-v1\0");
    for name in files {
        let path = root.join(&name);
        if !fs::symlink_metadata(&path)?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "source input must be a regular file",
            ));
        }
        let bytes = fs::read(path)?;
        // Both names and bytes are framed with unsigned 64-bit big-endian lengths.
        hash.update((name.len() as u64).to_be_bytes());
        hash.update(name.as_bytes());
        hash.update((bytes.len() as u64).to_be_bytes());
        hash.update(&bytes);
        watched.push(name);
    }
    watched.sort();
    Ok(Fingerprint {
        sha256: format!("{:x}", hash.finalize()),
        watched,
    })
}

fn collect(
    root: &Path,
    directory: &str,
    rust_only: bool,
    files: &mut Vec<String>,
    watched: &mut Vec<String>,
) -> io::Result<()> {
    if !fs::symlink_metadata(root.join(directory))?
        .file_type()
        .is_dir()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "source input must be a directory",
        ));
    }
    watched.push(directory.to_owned());
    for entry in fs::read_dir(root.join(directory))? {
        let entry = entry?;
        let name = entry.file_name().into_string().map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "source input name must be UTF-8",
            )
        })?;
        let relative = format!("{directory}/{name}");
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect(root, &relative, rust_only, files, watched)?;
        } else if kind.is_file() {
            if !rust_only || Path::new(&name).extension().is_some_and(|ext| ext == "rs") {
                files.push(relative);
            }
        } else {
            // Never follow links outside the selected tree (or hash machine-specific targets).
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "source inputs cannot contain symlinks or special files",
            ));
        }
    }
    Ok(())
}
