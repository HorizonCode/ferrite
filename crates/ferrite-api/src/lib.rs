//! Programmatic Ferrite client (`ferrite-api`).
//!
//! ```no_run
//! # async fn demo() -> anyhow::Result<()> {
//! let mut client = ferrite_api::connect().await?;
//! let apps = client.list().await?;
//! println!("{} app(s) managed", apps.len());
//! # Ok(()) }
//! ```

pub mod client;
pub mod web;

pub use client::{Bus, Client};
pub use ferrite_proto::events::{Event, Subscription};
pub use ferrite_proto::{Command, ExecMode, ProcStatus, ProcessRecord, Reply, StartOptions};

/// Connect to the daemon, starting it if necessary.
pub async fn connect() -> anyhow::Result<Client> {
    Client::connect().await
}

/// Disconnect (closes the socket; the daemon keeps running).
pub fn disconnect(client: Client) {
    drop(client);
}
