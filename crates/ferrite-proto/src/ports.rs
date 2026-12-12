//! The ports an app declares: published container ports, and a `PORT`
//! variable for a script app. Used by `fe ports` and the dashboard.

use serde::{Deserialize, Serialize};

use crate::record::ProcessRecord;

/// Where a port comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Container,
    Env,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Container => "container",
            Source::Env => "env",
        }
    }
}

/// One host port of one app, before a probe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeclaredPort {
    pub id: i64,
    pub name: String,
    pub host: u16,
    /// The port inside the container, when it is known.
    pub container: Option<u16>,
    pub source: Source,
}

/// Every port of one app, one entry per host port. A stopped app is included;
/// the caller decides whether to probe it.
pub fn declared(record: &ProcessRecord) -> Vec<DeclaredPort> {
    if record.compose.is_some() {
        // Compose apps keep their ports in the Compose file.
        return Vec::new();
    }
    let mut rows = Vec::new();
    for container in &record.containers {
        for spec in &container.ports {
            let Some((host, target)) = container_port(spec) else {
                continue;
            };
            rows.push(DeclaredPort {
                id: record.id,
                name: record.name.clone(),
                host,
                container: target,
                source: Source::Container,
            });
        }
    }
    if record.containers.is_empty() {
        for (key, value) in &record.env {
            let Some(port) = env_port(key, value) else {
                continue;
            };
            rows.push(DeclaredPort {
                id: record.id,
                name: record.name.clone(),
                host: port,
                container: None,
                source: Source::Env,
            });
        }
    }
    // One row per host port; a spec with a container port wins over a bare one.
    rows.sort_by(|a, b| {
        a.host
            .cmp(&b.host)
            .then(a.container.is_none().cmp(&b.container.is_none()))
    });
    rows.dedup_by(|a, b| a.host == b.host);
    rows
}

/// Read a published port spec: `80`, `8080:80`, `127.0.0.1:5432:5432`,
/// `8080:80/udp`. Ranges and IPv6 forms are not shown.
fn container_port(spec: &str) -> Option<(u16, Option<u16>)> {
    let spec = spec.trim();
    let spec = spec
        .split_once('/')
        .map(|(ports, _)| ports)
        .unwrap_or(spec)
        .trim();
    if spec.is_empty() || spec.contains('[') || spec.contains('-') {
        return None;
    }
    let parts: Vec<&str> = spec.split(':').collect();
    let (host, target) = match parts.as_slice() {
        [port] => (*port, None),
        [host, target] => (*host, Some(*target)),
        // An IPv4 bind address in front of the pair is not a port.
        [_, host, target] => (*host, Some(*target)),
        _ => return None,
    };
    let host = host.trim().parse::<u16>().ok().filter(|port| *port != 0)?;
    let target = match target {
        Some(target) => Some(
            target
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|port| *port != 0)?,
        ),
        None => None,
    };
    Some((host, target))
}

/// `PORT`, `port` and `HTTP_PORT` hold the port of a script app.
fn env_port(key: &str, value: &str) -> Option<u16> {
    let key = key.trim().to_ascii_uppercase();
    if key != "PORT" && !key.ends_with("_PORT") {
        return None;
    }
    value.trim().parse::<u16>().ok().filter(|port| *port != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(name: &str) -> ProcessRecord {
        ProcessRecord {
            name: name.into(),
            ..Default::default()
        }
    }

    #[test]
    fn reads_published_port_specs() {
        assert_eq!(container_port("8080:80"), Some((8080, Some(80))));
        assert_eq!(container_port("80"), Some((80, None)));
        assert_eq!(
            container_port("127.0.0.1:5432:5432"),
            Some((5432, Some(5432)))
        );
        assert_eq!(container_port("8080:80/udp"), Some((8080, Some(80))));
        assert_eq!(container_port(" 9000:9000 "), Some((9000, Some(9000))));
    }

    #[test]
    fn skips_port_specs_it_cannot_read() {
        assert_eq!(container_port("8000-8005:8000-8005"), None);
        assert_eq!(container_port("[::1]:8080:80"), None);
        assert_eq!(container_port("0:80"), None);
        assert_eq!(container_port(""), None);
        assert_eq!(container_port("http:80"), None);
    }

    #[test]
    fn finds_env_ports() {
        assert_eq!(env_port("PORT", "3000"), Some(3000));
        assert_eq!(env_port("HTTP_PORT", "8080"), Some(8080));
        assert_eq!(env_port("port", " 5000 "), Some(5000));
        assert_eq!(env_port("PORT", "not-a-port"), None);
        assert_eq!(env_port("PORT", "0"), None);
        assert_eq!(env_port("DATABASE_URL", "5432"), None);
        assert_eq!(env_port("IMPORT", "5432"), None);
    }

    #[test]
    fn script_apps_use_the_env_port() {
        let mut rec = record("api");
        rec.env.insert("PORT".into(), "3000".into());
        let rows = declared(&rec);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].host, 3000);
        assert_eq!(rows[0].container, None);
        assert_eq!(rows[0].source, Source::Env);
    }

    #[test]
    fn container_apps_use_published_ports() {
        let mut rec = record("cache");
        rec.env.insert("PORT".into(), "9999".into());
        rec.containers = vec![crate::config::ContainerSpec {
            image: "redis:7".into(),
            ports: vec!["6379:6379".into(), "6379".into()],
            ..Default::default()
        }];
        // `6379:6379` and `6379` name the same host port: one row remains,
        // and it keeps the container port.
        let rows = declared(&rec);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].host, 6379);
        assert_eq!(rows[0].container, Some(6379));
        assert_eq!(rows[0].source, Source::Container);
    }

    #[test]
    fn compose_apps_declare_no_ports() {
        let mut rec = record("web");
        rec.env.insert("PORT".into(), "3000".into());
        rec.compose = Some(crate::config::ComposeSpec {
            file: "compose.yaml".into(),
            ..Default::default()
        });
        assert!(declared(&rec).is_empty());
    }
}
