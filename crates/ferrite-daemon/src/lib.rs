//! Ferrite daemon: the long-lived process manager ("God process").

pub mod alerts;
pub mod container;
pub mod daemon;
pub mod dump;
pub mod health;
pub mod logs;
pub mod metrics;
pub mod proc;
pub mod server;
pub mod supervisor;
pub mod watch;
pub mod watch_native;

pub use daemon::Daemon;
