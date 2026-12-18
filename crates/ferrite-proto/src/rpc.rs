//! Request/response RPC types for the daemon socket.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::StartOptions;
use crate::record::ProcessRecord;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    pub cmd: Command,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum Command {
    Ping,
    Info,
    List {
        #[serde(default)]
        include_modules: bool,
    },
    Describe {
        targets: Vec<String>,
    },
    Start {
        apps: Vec<StartOptions>,
        #[serde(default)]
        env: Option<String>,
        #[serde(default)]
        only: Vec<String>,
        #[serde(default)]
        force: bool,
    },
    Stop {
        targets: Vec<String>,
    },
    Restart {
        targets: Vec<String>,
        #[serde(default)]
        env: Option<BTreeMap<String, String>>,
    },
    Reload {
        targets: Vec<String>,
        #[serde(default)]
        graceful: bool,
        #[serde(default)]
        env: Option<BTreeMap<String, String>>,
    },
    Delete {
        targets: Vec<String>,
        /// Also remove the app's containers from the engine.
        #[serde(default)]
        containers: bool,
        /// Also remove the app's volumes (implies `containers`).
        #[serde(default)]
        volumes: bool,
    },
    Scale {
        name: String,
        spec: String,
    },
    Reset {
        targets: Vec<String>,
    },
    Kill,
    Save {
        /// Write the dump even when the process list is empty.
        #[serde(default)]
        force: bool,
    },
    Resurrect {
        #[serde(default)]
        force: bool,
    },
    Flush {
        targets: Vec<String>,
    },
    ReloadLogs,
    SendSignal {
        signal: String,
        targets: Vec<String>,
    },
    Send {
        targets: Vec<String>,
        message: String,
    },
    Broadcast {
        targets: Vec<String>,
        message: String,
    },
    Trigger {
        targets: Vec<String>,
        action: String,
        #[serde(default)]
        params: Value,
    },
    Env {
        targets: Vec<String>,
    },
    /// Replace the web token. The reply holds the new token, and every open
    /// dashboard session is signed out.
    RotateWebToken,
    /// Switch one module of one app on or off. The reply holds the new record of
    /// the app, with its module list.
    SetModule {
        target: String,
        module: String,
        enabled: bool,
    },
    /// Replace the whole module list of one app. The reply holds the new record.
    SetModules {
        target: String,
        modules: Vec<crate::config::ProcessModule>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Reply {
    Pong { pid: u32, version: String },
    Ok,
    Records { records: Vec<ProcessRecord> },
    Text { text: String },
    Json { value: Value },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    pub id: u64,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<Reply>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl Response {
    pub fn ok(id: u64, reply: Reply) -> Self {
        Response {
            id,
            ok: true,
            reply: Some(reply),
            error: None,
            warnings: Vec::new(),
        }
    }

    pub fn err(id: u64, message: impl Into<String>) -> Self {
        Response {
            id,
            ok: false,
            reply: None,
            error: Some(message.into()),
            warnings: Vec::new(),
        }
    }

    pub fn with_warnings(mut self, warnings: Vec<String>) -> Self {
        self.warnings = warnings;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_round_trip() {
        let cmds = vec![
            Command::Ping,
            Command::List {
                include_modules: true,
            },
            Command::Start {
                apps: vec![StartOptions::new("a.js")],
                env: Some("production".into()),
                only: vec!["a".into()],
                force: false,
            },
            Command::Stop {
                targets: vec!["0".into()],
            },
            Command::Scale {
                name: "api".into(),
                spec: "+2".into(),
            },
            Command::SendSignal {
                signal: "SIGTERM".into(),
                targets: vec!["all".into()],
            },
            Command::Broadcast {
                targets: vec!["api".into()],
                message: "hello".into(),
            },
        ];
        for cmd in cmds {
            let json = serde_json::to_string(&cmd).unwrap();
            let back: Command = serde_json::from_str(&json).unwrap();
            assert_eq!(format!("{cmd:?}"), format!("{back:?}"));
        }
    }

    #[test]
    fn error_responses_serialize() {
        let r = Response::err(7, "boom");
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains("\"ok\":false"));
        assert!(json.contains("boom"));
    }
}
