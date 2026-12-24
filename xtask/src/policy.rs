//! Rule #1, statically: the repository only ever contains small text files
//! that we wrote. See docs/asset-policy.md.
//!
//! This is an allowlist, not a blocklist: a file passes only if its name is
//! on the list, it is not too big, it is text, and it does not smuggle data
//! inside text (long hex/base64 runs). One file is no text, the save of the
//! benchmark, and only its exact content passes ([`EXCEPTIONS`]).
//!
//! This is the check that runs with the tests. The gate in front of every
//! commit and push is stricter and looks at the lines, too: tools/sauber.py.

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};

const MAX_FILE_SIZE: usize = 512 * 1024;
const MAX_ENCODED_RUN: usize = 512;

const ALLOWED_EXTENSIONS: &[&str] = &[
    "rs", "toml", "md", "txt", "lock", "yml", "yaml", "json", "hlsl", "hlsli", "ps1", "cmd", "sh",
    // Measuring scripts (tools/macos).
    "py",
    // Source patches applied to the Wine WinMac runs on (tools/macos/patches).
    "patch",
];
const ALLOWED_NAMES: &[&str] = &[
    ".gitignore",
    ".gitattributes",
    ".editorconfig",
    ".winmac-root",
    "pre-commit",
    "pre-push",
    "LICENSE",
    "NOTICE",
    "LICENSE-MIT",
    "LICENSE-APACHE",
];

/// Files explicitly exempted: the path, the name Git gives to exactly this
/// content (`git hash-object`), and the reason. Nothing else may join it.
const EXCEPTIONS: &[(&str, &str, &str)] = &[(
    "tools/starter/benchmark/save.zip",
    "77326014338b61ac1b9453e3cdd4ace7e2b5e718",
    "the one save for the benchmark, made by playing; no file of the game",
)];

/// Whether a file is one of [`EXCEPTIONS`], with exactly that content.
fn exempt(path: &str, blob: &str) -> bool {
    EXCEPTIONS.iter().any(|(p, b, _)| *p == path && *b == blob)
}

/// The name Git gives to the content of a file, in the index or on the disk.
fn blob(root: &Path, path: &str, staged: bool) -> Result<String> {
    let index = format!(":{path}");
    let args: &[&str] = if staged {
        &["rev-parse", &index]
    } else {
        &["hash-object", "--no-filters", "--", path]
    };
    let out = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .context("running git")?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Folders that never go in, whatever is in them. The published WinMac has
/// replacement shaders in the first one; this fork ships none and translates
/// the title's own programs on the Mac that runs them.
const NEVER: &[&str] = &["shaders/", "shader-replace/"];

/// Whether a path is in one of the folders of [`NEVER`], at any depth.
fn never(path: &str) -> bool {
    NEVER
        .iter()
        .any(|dir| path.starts_with(dir) || path.contains(&format!("/{dir}")))
}

/// Files that may be bigger than [`MAX_FILE_SIZE`], with a reason.
const BIG_FILES: &[(&str, &str)] = &[
    (
        "crates/winmac-shader/src/emit/lower.rs",
        "one Rust module that has grown; its text is part of the shader cache's key",
    ),
    (
        "tools/macos/metal-bridge.sh",
        "the whole Metal bridge is one text in this script",
    ),
];

/// Sources of this fork in other languages, each kind only where it lives.
const OUR_SOURCES: &[(&str, &[&str])] = &[
    ("Start.command", &["command"]),
    ("crates/winmac-gpu/src/copy.s", &["s"]),
    ("crates/winmac-hle/src/modules/crt_direct/", &["s"]),
    ("crates/winmac-hle/tests/title_draw/", &["c"]),
    ("crates/winmac-hle/tests/title_events/", &["c"]),
    ("crates/winmac-loader/tests/title_seh/", &["c"]),
    ("tools/hybrid/", &["c"]),
    ("tools/macos/dualsense.m", &["m"]),
    ("tools/shader-werkstatt/", &["m"]),
    ("tools/starter/", &["command", "plist", "swift"]),
];

/// Signatures of formats that must never be committed.
const FORBIDDEN_MAGIC: &[(&[u8], &str)] = &[
    (b"MZ", "PE executable"),
    (b"DXBC", "shader container"),
    (b"DDS ", "DDS texture"),
    (b"RIFF", "RIFF (audio/video)"),
    (b"BC\xC0\xDE", "LLVM bitcode"),
    (b"Microsoft C/C++ MSF", "PDB"),
    (b"!<arch>", "library archive"),
    (b"PK\x03\x04", "zip"),
    (b"7z\xBC\xAF", "7-zip"),
    (b"MSCF", "cabinet"),
    (b"\xD0\xCF\x11\xE0", "MSI/OLE"),
];

pub fn run(root: &Path, staged: bool) -> Result<()> {
    let files = list_files(root, staged)?;
    let mut violations = Vec::new();
    for path in &files {
        if EXCEPTIONS.iter().any(|(p, ..)| p == path) && exempt(path, &blob(root, path, staged)?) {
            continue;
        }
        let content = if staged {
            let out = Command::new("git")
                .args(["show", &format!(":{path}")])
                .current_dir(root)
                .output()?;
            if !out.status.success() {
                continue; // deleted in the index
            }
            out.stdout
        } else {
            match std::fs::read(root.join(path)) {
                Ok(c) => c,
                Err(_) => continue,
            }
        };
        for problem in check(path, &content) {
            violations.push(format!("{path}: {problem}"));
        }
    }
    if violations.is_empty() {
        println!("asset policy: {} files ok", files.len());
        return Ok(());
    }
    for v in &violations {
        eprintln!("POLICY: {v}");
    }
    bail!(
        "{} asset-policy violation(s). Nothing from the game may be committed; \
         see docs/asset-policy.md",
        violations.len()
    )
}

fn list_files(root: &Path, staged: bool) -> Result<Vec<String>> {
    let git = |args: &[&str]| -> Result<Option<Vec<String>>> {
        let out = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .context("running git")?;
        if !out.status.success() {
            return Ok(None);
        }
        Ok(Some(
            out.stdout
                .split(|&b| b == 0)
                .filter(|s| !s.is_empty())
                .map(|s| String::from_utf8_lossy(s).replace('\\', "/"))
                .collect(),
        ))
    };
    if staged {
        return git(&[
            "diff",
            "--cached",
            "--name-only",
            "--diff-filter=ACMR",
            "-z",
        ])?
        .context("--staged needs a git repository");
    }
    if let Some(mut tracked) = git(&[
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
    ])? {
        tracked.sort();
        tracked.dedup();
        return Ok(tracked);
    }
    // Not a git repository: walk everything except build output.
    Ok(walkdir::WalkDir::new(root)
        .into_iter()
        .filter_entry(|e| !matches!(e.file_name().to_str(), Some("target" | ".git")))
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| {
            e.path()
                .strip_prefix(root)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
        })
        .collect())
}

/// All problems with one file. Pure, for testing.
pub fn check(path: &str, content: &[u8]) -> Vec<String> {
    let mut problems = Vec::new();
    if never(path) {
        problems.push("a folder of replacement shaders; they never go in".to_owned());
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    // Our own pictures for the README (drawings and screenshots of the Mac
    // port, never game content), and only in docs/images.
    let readme_art = path.starts_with("docs/images/")
        && matches!(ext.as_deref(), Some("svg" | "png" | "jpg" | "jpeg" | "gif"));
    // Our own C, Objective-C and Metal sources of the native Metal bridge's
    // probes and tests (docs/metal), and only in the two folders they live in.
    let metal_source = (path.starts_with("tools/metal/")
        || path.starts_with("crates/winmac-metal-proto/tests/metal/"))
        && matches!(ext.as_deref(), Some("m" | "c" | "h" | "metal"));
    // The native Mac launcher, its build script and its test are text sources.
    let launcher_source = matches!(
        path,
        "tools/macos/tests/Launcher.swift" | "tools/macos/tests/FrameMotion.swift" | "tools/macos/launcher/Info.plist"
    ) || (path.starts_with("tools/macos/launcher/") && ext.as_deref() == Some("swift"));
    let our_source = OUR_SOURCES.iter().any(|(place, kinds)| {
        path.starts_with(place) && ext.as_deref().is_some_and(|e| kinds.contains(&e))
    });
    let allowed = readme_art
        || launcher_source
        || metal_source
        || our_source
        || ALLOWED_NAMES.contains(&name)
        || ext
            .as_deref()
            .is_some_and(|e| ALLOWED_EXTENSIONS.contains(&e));
    if !allowed {
        problems.push("file type not on the allowlist".to_owned());
    }
    if content.len() > MAX_FILE_SIZE && !BIG_FILES.iter().any(|(p, _)| *p == path) {
        problems.push(format!(
            "{} bytes exceeds the {MAX_FILE_SIZE}-byte limit",
            content.len()
        ));
    }
    for (magic, what) in FORBIDDEN_MAGIC {
        if content.starts_with(magic) {
            problems.push(format!("looks like a {what}"));
        }
    }
    // A patch can carry binary files as text (base85 lines, short and full
    // of punctuation, so the run checks below do not see them).
    if ext.as_deref() == Some("patch") && has_binary_patch(content) {
        problems.push("a binary patch (embedded data)".to_owned());
    }
    if content.contains(&0) {
        problems.push("binary content (NUL bytes)".to_owned());
    } else if let Some(run) = longest_encoded_run(content)
        && run > MAX_ENCODED_RUN
    {
        problems.push(format!("{run}-character hex/base64 run (embedded data?)"));
    } else {
        let digits = longest_hex_literal_run(content);
        if digits > MAX_ENCODED_RUN {
            problems.push(format!(
                "{digits} hex digits in one run of \\x/0x literals (embedded data?)"
            ));
        }
    }
    problems
}

/// Whether a patch has a section that carries a binary change as text,
/// which is how `git diff --binary` writes one.
fn has_binary_patch(content: &[u8]) -> bool {
    content
        .split(|&b| b == b'\n')
        .any(|line| line.starts_with(b"GIT binary patch"))
}

/// Longest run of characters that could be hex or base64 payload.
fn longest_encoded_run(content: &[u8]) -> Option<usize> {
    let is_payload = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=');
    content.split(|b| !is_payload(b)).map(<[u8]>::len).max()
}

/// Most hex digits in `\xNN` escapes or `0x` literals with only commas,
/// whitespace or backslashes between them: a byte string or `xxd -i` array,
/// which `longest_encoded_run` sees as many 3- or 4-character runs.
/// shortcut: decimal arrays (`[77, 90, ...]`) still pass, add a literal count if one shows up.
fn longest_hex_literal_run(content: &[u8]) -> usize {
    let (mut i, mut run, mut longest) = (0, 0, 0);
    while i < content.len() {
        match &content[i..] {
            [b'\\' | b'0', b'x' | b'X', rest @ ..] => {
                let len = rest
                    .iter()
                    .take_while(|b| b.is_ascii_hexdigit() || **b == b'_')
                    .count();
                run += rest[..len].iter().filter(|b| b.is_ascii_hexdigit()).count();
                longest = longest.max(run);
                // Skip a type suffix such as `u8` or `u32`.
                let suffix = rest[len..]
                    .iter()
                    .take_while(|b| b.is_ascii_alphanumeric())
                    .count();
                i += 2 + len + suffix;
            }
            [b, ..] if matches!(b, b',' | b'\\') || b.is_ascii_whitespace() => i += 1,
            _ => {
                run = 0;
                i += 1;
            }
        }
    }
    longest
}

#[cfg(test)]
mod tests {
    use super::{EXCEPTIONS, check, exempt};

    #[test]
    fn the_save_of_the_benchmark_passes_only_as_it_is() {
        let (path, blob, _) = EXCEPTIONS[0];
        assert_eq!(EXCEPTIONS.len(), 1);
        assert!(exempt(path, blob));
        assert!(!exempt(path, &"0".repeat(40)) && !exempt(path, ""));
        assert!(!exempt("tools/starter/other/save.zip", blob) && !exempt("save.zip", blob));
        assert!(!check(path, b"PK\x03\x04").is_empty(), "every other archive");
    }

    #[test]
    fn replacement_shaders_never_go_in() {
        for path in [
            "shaders/replace/0123456789abcdef.compute.hlsl",
            "shaders/replace/0123456789abcdef.compute.txt",
            "tools/x/shader-replace/notes.md",
        ] {
            assert!(!check(path, b"text\n").is_empty(), "{path}");
        }
        assert!(check("crates/winmac-shader/src/lib.rs", b"text\n").is_empty());
    }

    #[test]
    fn our_other_sources_pass_only_in_their_places() {
        for path in [
            "Start.command",
            "tools/hybrid/wine.c",
            "tools/starter/app/App.swift",
            ".githooks/pre-push",
        ] {
            assert!(check(path, b"text\n").is_empty(), "{path}");
        }
        for path in ["tools/other/wine.c", "docs/App.swift", "crates/x/src/y.s"] {
            assert!(!check(path, b"text\n").is_empty(), "{path}");
        }
    }

    #[test]
    fn only_the_named_files_may_be_big() {
        let big = b"a \n".repeat(200 * 1024);
        assert!(check("tools/macos/metal-bridge.sh", &big).is_empty());
        assert!(!check("tools/macos/other.sh", &big).is_empty());
    }

    /// Enforces the policy wherever tests run, even in clones without the hook.
    #[test]
    fn repository_passes_policy() {
        // The check lists files with git. Where git cannot be started, as
        // inside Wine on the macOS test runs, there is nothing to check.
        if std::process::Command::new("git")
            .arg("--version")
            .output()
            .is_err()
        {
            eprintln!("git cannot be started here: policy not checked");
            return;
        }
        super::run(&crate::workspace_root(), false).unwrap();
    }

    #[test]
    fn accepts_source() {
        assert!(check("crates/x/src/lib.rs", b"fn main() {}\n").is_empty());
        assert!(check(".gitignore", b"/target/\n").is_empty());
        assert!(check(".githooks/pre-commit", b"#!/bin/sh\n").is_empty());
        assert!(check("tools/macos/patches/x.patch", b"--- a/x.c\n+++ b/x.c\n").is_empty());
    }

    /// `.patch` files get the same size, magic, binary and hex checks as
    /// any other file, and a binary patch is refused.
    #[test]
    fn patches_pass_the_same_checks() {
        let diff = |body: &str| format!("--- a/x.c\n+++ b/x.c\n@@ -1 +1 @@\n{body}\n");
        assert!(check("p.patch", diff("+int x;").as_bytes()).is_empty());
        let hex: String = synthetic(600).map(|b| format!("{b:02x}")).collect();
        assert!(
            !check("p.patch", diff(&format!("+\"{hex}\"")).as_bytes()).is_empty(),
            "hex run"
        );
        let escapes: String = synthetic(600).map(|b| format!("\\x{b:02x}")).collect();
        assert!(
            !check("p.patch", diff(&format!("+\"{escapes}\"")).as_bytes()).is_empty(),
            "escaped run"
        );
        let mut nul = diff("+int x;").into_bytes();
        nul.push(0);
        assert!(!check("p.patch", &nul).is_empty(), "NUL byte");
        assert!(!check("p.patch", b"DXBC\x01").is_empty(), "magic");
        assert!(
            !check("p.patch", &vec![b'a'; 600 * 1024]).is_empty(),
            "too big"
        );
        let binary = "diff --git a/f b/f\nGIT binary patch\nliteral 5\nMcmZQz00;m8000000\n\n";
        assert!(
            !check("p.patch", binary.as_bytes()).is_empty(),
            "binary patch"
        );
        // Other extensions are unchanged.
        assert!(check("notes.md", b"GIT binary patch is a phrase\n").is_empty());
    }

    #[test]
    fn metal_sources_pass_only_in_their_folders() {
        assert!(check("tools/metal/m0/m0metal.m", b"int main() {}\n").is_empty());
        assert!(
            check(
                "crates/winmac-metal-proto/tests/metal/bridge.metal",
                b"kernel void k() {}\n"
            )
            .is_empty()
        );
        assert!(!check("tools/other/x.m", b"int main() {}\n").is_empty());
        assert!(
            !check("tools/metal/x.m", b"MZ\x90\0").is_empty(),
            "magic still wins"
        );
    }

    #[test]
    fn rejects_game_like_files() {
        assert!(!check("assets/tex.dds", b"DDS \x7c\0\0\0").is_empty());
        assert!(
            !check("notes.txt", b"MZ\x90\0").is_empty(),
            "magic wins over extension"
        );
        assert!(
            !check("data.bin", b"hello").is_empty(),
            "extension not allowed"
        );
        assert!(
            !check("a.rs", &vec![b'a'; 600 * 1024]).is_empty(),
            "too big"
        );
    }

    #[test]
    fn rejects_data_smuggled_into_text() {
        let blob = format!("const DATA: &str = \"{}\";", "A1".repeat(400));
        assert!(!check("src/blob.rs", blob.as_bytes()).is_empty());
    }

    /// Synthetic bytes, never game data.
    fn synthetic(n: u32) -> impl Iterator<Item = u32> {
        (0..n).map(|i| (i * 37 + 11) % 256)
    }

    #[test]
    fn rejects_data_smuggled_as_an_escaped_byte_string() {
        // 4096 bytes as one unbroken `\xNN` hex run, the shape a byte-string
        // literal of copied data takes.
        let esc: String = synthetic(4096).map(|b| format!("\\x{b:02x}")).collect();
        let src = format!("pub const DATA: &[u8] = b\"{esc}\";\n");
        assert!(
            !check("src/data.rs", src.as_bytes()).is_empty(),
            "{} bytes of \\x-escaped hex passed",
            src.len()
        );
    }

    #[test]
    fn rejects_data_smuggled_as_a_hex_byte_array() {
        // `xxd -i` style: 4096 bytes as hex literals.
        let lits: Vec<String> = synthetic(4096).map(|b| format!("0x{b:02x}")).collect();
        let src = format!("pub const DATA: [u8; 4096] = [{}];\n", lits.join(", "));
        assert!(
            !check("src/data.rs", src.as_bytes()).is_empty(),
            "{} bytes of hex array passed",
            src.len()
        );
        // A short constant table, like the 16-entry ones in the tree, stays legal.
        let table: Vec<String> = synthetic(16).map(|w| format!("0x{w:08x}_u32")).collect();
        let src = format!(
            "const T: [u32; 16] = [\n    {},\n];\n",
            table.join(",\n    ")
        );
        assert!(check("src/table.rs", src.as_bytes()).is_empty());
    }
}
