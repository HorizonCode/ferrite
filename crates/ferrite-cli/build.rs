//! Stamp the short commit hash of a development build.
//!
//! A build from a release tag shows only the crate version. Any other build
//! shows the commit hash next to it: `0.3.0 (dev 7712085)`. The installer and
//! the release workflow have no `.git` directory or tag to read, so they pass
//! `FERRITE_BUILD_TAG` or `FERRITE_BUILD_COMMIT` instead.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=FERRITE_BUILD_TAG");
    println!("cargo:rerun-if-env-changed=FERRITE_BUILD_COMMIT");

    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    if let Some(dir) = git(&manifest, &["rev-parse", "--absolute-git-dir"]) {
        let dir = PathBuf::from(dir);
        // Re-run when HEAD or the checked-out branch moves.
        println!("cargo:rerun-if-changed={}", dir.join("HEAD").display());
        if let Some(reference) = git(&manifest, &["symbolic-ref", "-q", "HEAD"]) {
            if let Some(name) = reference.strip_prefix("refs/") {
                println!("cargo:rerun-if-changed={}", dir.join(name).display());
            }
        }
        println!(
            "cargo:rerun-if-changed={}",
            dir.join("packed-refs").display()
        );
    }

    let tag = env_var("FERRITE_BUILD_TAG")
        .or_else(|| git(&manifest, &["describe", "--tags", "--exact-match", "HEAD"]));
    let commit = if tag.is_some() {
        None
    } else {
        env_var("FERRITE_BUILD_COMMIT")
            .or_else(|| git(&manifest, &["rev-parse", "--short=7", "HEAD"]))
    };
    println!(
        "cargo:rustc-env=FERRITE_COMMIT={}",
        commit.as_deref().unwrap_or("")
    );
}

fn env_var(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?.trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}
