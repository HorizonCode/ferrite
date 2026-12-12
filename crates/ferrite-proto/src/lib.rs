pub mod compose;
pub mod config;
pub mod cron;
pub mod doctor;
pub mod ecosystem;
pub mod endpoint;
pub mod error;
pub mod events;
pub mod framing;
pub mod glob;
pub mod lock;
pub mod logsearch;
pub mod paths;
pub mod pm2;
pub mod ports;
pub mod record;
pub mod rpc;
pub mod secrets;
pub mod setup;
pub mod util;

pub use config::{
    ExecMode, GlobalConfig, RotationSettings, Setting, StartOptions, Watch, DEFAULT_NAMESPACE,
    SETTINGS,
};
pub use error::{Error, Result};
pub use events::{Event, Subscription};
pub use paths::Paths;
pub use record::{HistorySample, ProcStatus, ProcessRecord, VcsInfo};
pub use rpc::{Command, Reply, Request, Response};

/// Version of the wire protocol spoken by this build.
pub const PROTOCOL_VERSION: u32 = 1;

/// Crate version string.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Major/minor of the build, used for daemon/CLI mismatch detection.
pub fn version_major_minor() -> String {
    let mut it = VERSION.split('.');
    let major = it.next().unwrap_or("0");
    let minor = it.next().unwrap_or("0");
    format!("{major}.{minor}")
}
