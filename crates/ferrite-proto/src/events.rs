//! Events published on `pub.sock` (newline delimited JSON).

use serde::{Deserialize, Serialize};
use serde_json::Value;

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "channel", rename_all = "snake_case")]
pub enum Event {
    Process {
        id: i64,
        name: String,
        event: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pid: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        code: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        signal: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    LogOut {
        id: i64,
        name: String,
        line: String,
    },
    LogErr {
        id: i64,
        name: String,
        line: String,
    },
    Msg {
        id: i64,
        name: String,
        data: Value,
    },
    Daemon {
        event: String,
        message: String,
    },
}

/// Which events a subscriber wants.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Subscription {
    #[serde(default)]
    pub ids: Vec<i64>,
    #[serde(default)]
    pub names: Vec<String>,
    #[serde(default = "default_true")]
    pub process: bool,
    #[serde(default = "default_true")]
    pub out: bool,
    #[serde(default = "default_true")]
    pub err: bool,
    #[serde(default = "default_true")]
    pub msg: bool,
}

impl Default for Subscription {
    fn default() -> Self {
        Subscription {
            ids: Vec::new(),
            names: Vec::new(),
            process: true,
            out: true,
            err: true,
            msg: true,
        }
    }
}

impl Subscription {
    pub fn for_targets(ids: Vec<i64>, names: Vec<String>) -> Self {
        Subscription {
            ids,
            names,
            ..Default::default()
        }
    }

    fn target_matches(&self, id: i64, name: &str) -> bool {
        if self.ids.is_empty() && self.names.is_empty() {
            return true;
        }
        self.ids.contains(&id) || self.names.iter().any(|n| n == name)
    }

    pub fn matches(&self, event: &Event) -> bool {
        match event {
            Event::Process { id, name, .. } => self.process && self.target_matches(*id, name),
            Event::LogOut { id, name, .. } => self.out && self.target_matches(*id, name),
            Event::LogErr { id, name, .. } => self.err && self.target_matches(*id, name),
            Event::Msg { id, name, .. } => self.msg && self.target_matches(*id, name),
            Event::Daemon { .. } => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscriptions_filter_by_target() {
        let sub = Subscription::for_targets(vec![1], vec![]);
        let hit = Event::LogOut {
            id: 1,
            name: "api".into(),
            line: "hi".into(),
        };
        let miss = Event::LogOut {
            id: 2,
            name: "web".into(),
            line: "hi".into(),
        };
        assert!(sub.matches(&hit));
        assert!(!sub.matches(&miss));

        let none = Subscription {
            out: false,
            ..Default::default()
        };
        assert!(!none.matches(&hit));
    }

    #[test]
    fn events_are_tagged_json() {
        let ev = Event::Process {
            id: 0,
            name: "a".into(),
            event: "online".into(),
            pid: Some(10),
            code: None,
            signal: None,
            message: None,
        };
        let json = serde_json::to_string(&ev).unwrap();
        assert!(json.contains("\"channel\":\"process\""));
        assert!(!json.contains("code"));
    }
}
