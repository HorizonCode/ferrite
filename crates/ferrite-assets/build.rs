//! Embed the built web UI (`web/` → `crates/ferrite-assets/web`) at compile
//! time. The build succeeds without the bundle so the CLI/API still compile;
//! `web` then serves a short "not built" message.

use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let web = manifest.join("web");
    println!("cargo:rerun-if-changed={}", web.display());

    if !web.join("index.html").is_file() {
        println!(
            "cargo:warning=web UI assets are missing; run `npm --prefix web install && npm --prefix web run build`"
        );
    }

    let mut files = Vec::new();
    collect(&web, &mut files);
    files.sort();

    let mut source = String::from("pub static WEB_ASSETS: &[(&str, &[u8], &str)] = &[\n");
    for file in &files {
        let relative = file
            .strip_prefix(&web)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/");
        let path = file.to_string_lossy();
        source.push_str(&format!(
            "    ({relative:?}, include_bytes!({:?}), {:?}),\n",
            path.as_ref(),
            mime(&relative)
        ));
    }
    source.push_str("];\n");

    let out = PathBuf::from(env::var("OUT_DIR").expect("out dir"));
    fs::write(out.join("web_assets.rs"), source).expect("write embedded web assets");
}

fn collect(dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, files);
        } else if path.is_file() {
            files.push(path);
        }
    }
}

fn mime(name: &str) -> &'static str {
    match name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "map" => "application/json",
        _ => "application/octet-stream",
    }
}
