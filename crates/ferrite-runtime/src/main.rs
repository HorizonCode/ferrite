//! `fe-runtime`: PM2-runtime equivalent for containers.
//!
//! The runtime forwards signals and reaps orphans, so it runs on Unix only.

#[cfg(unix)]
#[path = "unix.rs"]
mod unix_main;

#[cfg(unix)]
#[tokio::main]
async fn main() -> std::process::ExitCode {
    unix_main::main().await
}

#[cfg(not(unix))]
fn main() {
    eprintln!("fe-runtime needs a Unix host: it forwards signals and reaps orphans");
    std::process::exit(1);
}
