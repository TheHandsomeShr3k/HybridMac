//! `WINMAC_SHADER_SOURCE_HASH`: what the translator is built from (this
//! crate's sources, manifest and build script, the workspace's lock file
//! and the compiler's version), for caches of translations
//! (`winmac_shader::SOURCE_HASH`).
//!
//! `same-key.txt` lists sources that translate exactly like earlier ones,
//! because only remarks or tests changed, and the key of those: with it a
//! Mac keeps the shaders it has already translated. An entry is for one
//! hash only, so every other change gets a key of its own, as before.

use std::hash::{DefaultHasher, Hasher};
use std::path::{Path, PathBuf};

fn main() {
    let dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let mut files = vec![
        dir.join("Cargo.toml"),
        dir.join("build.rs"),
        dir.join("../../Cargo.lock"),
    ];
    sources(&dir.join("src"), &mut files);
    files.sort();
    // SipHash with fixed keys: stable for one compiler, whose version is
    // hashed too.
    let mut h = DefaultHasher::new();
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let version = std::process::Command::new(rustc).arg("-vV").output();
    h.write(&version.map(|o| o.stdout).unwrap_or_default());
    for f in &files {
        let name = f
            .strip_prefix(&dir)
            .unwrap_or(f)
            .to_string_lossy()
            .replace('\\', "/");
        h.write(name.as_bytes());
        h.write(&std::fs::read(f).unwrap_or_default());
    }
    for watched in [
        "src",
        "Cargo.toml",
        "build.rs",
        "same-key.txt",
        "../../Cargo.lock",
    ] {
        println!("cargo:rerun-if-changed={watched}");
    }
    let hash = format!("{:016x}", h.finish());
    // Only for reading in the build's `output`, when a new entry is due.
    println!("cargo:source_hash={hash}");
    println!(
        "cargo:rustc-env=WINMAC_SHADER_SOURCE_HASH={}",
        key_of(&dir, &hash)
    );
}

/// The key `same-key.txt` names for this hash, or the hash itself.
fn key_of(dir: &Path, hash: &str) -> String {
    let list = std::fs::read_to_string(dir.join("same-key.txt")).unwrap_or_default();
    list.lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some((words.next()?, words.next()?))
        })
        .find(|(from, _)| *from == hash)
        .map_or_else(|| hash.to_owned(), |(_, key)| key.to_owned())
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else {
            out.push(path);
        }
    }
}
