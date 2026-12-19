use std::fs;
use std::path::Path;
use std::process::Command;

// Keep the dirty check and Cargo's rebuild triggers scoped to the same inputs.
const INPUTS: &[&str] = &[
    "build.rs",
    "Cargo.toml",
    "Cargo.lock",
    "src",
    "tests",
    "docs",
    "README.md",
    "CONTRIBUTING.md",
    "LICENSE",
    "THIRD_PARTY_NOTICES.md",
];

fn git(args: &[&str]) -> Option<String> {
    let result = Command::new("git")
        .arg("--no-optional-locks")
        .args(args)
        .output()
        .ok()?;
    result
        .status
        .success()
        .then(|| String::from_utf8_lossy(&result.stdout).trim().to_owned())
}

fn checkout() -> Option<(String, bool)> {
    // Git resolves paths for linked worktrees as well as ordinary checkouts.
    let branch = git(&["symbolic-ref", "-q", "HEAD"]);
    let mut paths = vec!["rev-parse"];
    for name in ["HEAD", "index", "packed-refs", "logs/HEAD"]
        .into_iter()
        .chain(branch.as_deref())
    {
        paths.extend(["--git-path", name]);
    }
    for path in git(&paths)?.lines().filter(|p| Path::new(p).exists()) {
        println!("cargo::rerun-if-changed={path}");
    }
    let hash = git(&["rev-parse", "--verify", "HEAD"])?;
    let mut status = vec!["status", "--porcelain", "--untracked-files=normal", "--"];
    status.extend_from_slice(INPUTS);
    Some((hash, !git(&status)?.is_empty()))
}

fn valid_hash(hash: &str) -> bool {
    matches!(hash.len(), 40 | 64) && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

fn archive() -> Option<(String, bool)> {
    // git archive expands this placeholder via .gitattributes.
    let hash = "$Format:%H$";
    if valid_hash(hash) {
        return Some((hash.to_owned(), false));
    }

    // Cargo writes this file when packaging a Git checkout. Read only its
    // generated git object, falling back if the format is unfamiliar.
    let path = ".cargo_vcs_info.json";
    let data = fs::read_to_string(path).ok()?;
    println!("cargo::rerun-if-changed={path}");
    let (_, git) = data.split_once("\"git\"")?;
    let (_, object) = git.split_once('{')?;
    let (fields, _) = object.split_once('}')?;
    let mut hash = None;
    let mut dirty = false;
    for field in fields.split(',') {
        let (key, value) = field.split_once(':')?;
        match key.trim() {
            "\"sha1\"" => {
                hash = Some(
                    value
                        .trim()
                        .strip_prefix('"')?
                        .strip_suffix('"')?
                        .to_owned(),
                )
            }
            "\"dirty\"" => dirty = value.trim().parse().ok()?,
            _ => {}
        }
    }
    Some((hash?, dirty))
}

fn main() {
    for path in INPUTS {
        println!("cargo::rerun-if-changed={path}");
    }
    // A packaged crate can be extracted inside another repository.
    let revision = if Path::new(".git").exists() {
        checkout()
    } else {
        archive()
    };
    let (short, full) = match revision.filter(|(hash, _)| valid_hash(hash)) {
        Some((hash, dirty)) => {
            let suffix = if dirty { "-dirty" } else { "" };
            (
                format!("{}{suffix}", &hash[..12]),
                format!("{hash}{suffix}"),
            )
        }
        None => {
            let version = format!("{} (Git revision unavailable)", env!("CARGO_PKG_VERSION"));
            (version.clone(), version)
        }
    };
    println!("cargo::rustc-env=MGENCHECK_VERSION={short}");
    println!("cargo::rustc-env=MGENCHECK_LONG_VERSION={full}");
}
