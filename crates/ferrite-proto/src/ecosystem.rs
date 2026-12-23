//! Ecosystem / config file loading (`ecosystem.config.*`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use serde_json::Value;

use crate::config::StartOptions;

/// File names searched, in order, when a command is given no explicit file.
pub const SEARCH_NAMES: &[&str] = &[
    "ecosystem.config.js",
    "ecosystem.config.cjs",
    "ecosystem.config.json",
    "ecosystem.config.yaml",
    "ecosystem.config.yml",
    "ecosystem.config.toml",
    "ferrite.config.js",
    "ferrite.config.cjs",
    "ferrite.config.json",
    "ferrite.config.yaml",
    "ferrite.config.yml",
    "ferrite.config.toml",
    "pm2.config.js",
    "pm2.config.json",
    "process.json",
];

#[derive(Debug, Clone)]
pub struct Ecosystem {
    pub path: PathBuf,
    pub apps: Vec<StartOptions>,
    pub deploy: Option<Value>,
    pub extra: BTreeMap<String, Value>,
    pub warnings: Vec<String>,
}

impl Ecosystem {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let value: Value = match ext.as_str() {
            "json" | "" => serde_json::from_str(&text)
                .map_err(|e| anyhow!("invalid JSON in {}: {e}", path.display()))?,
            "yaml" | "yml" => serde_yaml::from_str(&text)
                .map_err(|e| anyhow!("invalid YAML in {}: {e}", path.display()))?,
            "toml" => {
                // `toml` 1.x parses single values via `FromStr`; documents go
                // through the serde entry point.
                let parsed: toml::Value = toml::from_str(&text)
                    .map_err(|e| anyhow!("invalid TOML in {}: {e}", path.display()))?;
                serde_json::to_value(parsed)?
            }
            "js" | "cjs" | "mjs" => load_js(path)?,
            other => {
                return Err(anyhow!(
                    "unsupported ecosystem file extension `.{other}` ({})",
                    path.display()
                ));
            }
        };
        Self::from_value(path, value)
    }

    pub fn from_value(path: &Path, value: Value) -> Result<Self> {
        let mut warnings = Vec::new();
        let base_dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let (apps_value, deploy, extra) = match value {
            Value::Object(mut map) => {
                let deploy = map.remove("deploy");
                let apps = match map.remove("apps") {
                    Some(v) => v,
                    None => {
                        if map.contains_key("script") {
                            warnings.push(
                                "ecosystem file has no `apps` array; treating it as a single app"
                                    .to_string(),
                            );
                            Value::Array(vec![Value::Object(map.clone())])
                        } else {
                            return Err(anyhow!(
                                "ecosystem file {} has no `apps` array",
                                path.display()
                            ));
                        }
                    }
                };
                let mut extra = BTreeMap::new();
                for (k, v) in map {
                    extra.insert(k, v);
                }
                (apps, deploy, extra)
            }
            other => {
                return Err(anyhow!(
                    "ecosystem file {} must contain an object, found {}",
                    path.display(),
                    type_name(&other)
                ));
            }
        };

        let entries = match apps_value {
            Value::Array(items) => items,
            other => {
                return Err(anyhow!(
                    "`apps` in {} must be an array, found {}",
                    path.display(),
                    type_name(&other)
                ));
            }
        };

        let mut apps = Vec::new();
        for (idx, entry) in entries.into_iter().enumerate() {
            let mut opts: StartOptions = serde_json::from_value(entry)
                .with_context(|| format!("invalid app entry #{idx} in {}", path.display()))?;
            if opts.script.is_empty() {
                let has_image = opts
                    .containers
                    .first()
                    .is_some_and(|spec| !spec.image.trim().is_empty());
                if !has_image && opts.compose.is_none() {
                    return Err(anyhow!(
                        "app entry #{idx} in {} has no `script`, `containers` or `compose`",
                        path.display()
                    ));
                }
            } else if !opts.shell && !Path::new(&opts.script).is_absolute() {
                // A shell app's `script` is a command line, not a file: leave
                // it alone (`sh -c` runs it in `cwd`, which is the file's
                // directory).
                let resolved = base_dir.join(&opts.script);
                opts.script = resolved.to_string_lossy().to_string();
            }
            if opts.cwd.is_none() {
                opts.cwd = Some(base_dir.to_string_lossy().to_string());
            }
            let mut w = opts.normalize();
            warnings.append(&mut w);
            apps.push(opts);
        }

        Ok(Ecosystem {
            path: path.to_path_buf(),
            apps,
            deploy,
            extra,
            warnings,
        })
    }

    /// Find an ecosystem file in `dir` using PM2's search order.
    pub fn find_in_dir(dir: &Path) -> Option<PathBuf> {
        for name in SEARCH_NAMES {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        None
    }

    pub fn is_ecosystem_path(path: &Path) -> bool {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        SEARCH_NAMES.iter().any(|n| *n == name)
            || name.starts_with("ecosystem.config.")
            || name.starts_with("ferrite.config.")
    }

    pub fn select(&self, only: &[String]) -> Vec<StartOptions> {
        if only.is_empty() {
            return self.apps.clone();
        }
        self.apps
            .iter()
            .filter(|app| only.iter().any(|o| *o == app.app_name()))
            .cloned()
            .collect()
    }
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

fn load_js(path: &Path) -> Result<Value> {
    let program = r#"
const p = process.argv[1];
let mod;
try {
  mod = require(p);
} catch (err) {
  process.stderr.write(String((err && err.stack) || err));
  process.exit(2);
}
if (mod && mod.default) mod = mod.default;
if (typeof mod === 'function') mod = mod();
process.stdout.write(JSON.stringify(mod));
"#;
    let output = std::process::Command::new("node")
        .arg("-e")
        .arg(program)
        .arg(path)
        .output()
        .map_err(|e| {
            anyhow!(
                "cannot execute Node.js to load {}: {e}. Use a .json/.yaml/.toml ecosystem file, or install Node.",
                path.display()
            )
        })?;
    if !output.status.success() {
        return Err(anyhow!(
            "Node.js failed to evaluate {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&text).map_err(|e| {
        anyhow!(
            "{} did not export a JSON-serialisable object: {e}",
            path.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str, body: &str) -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ferrite-eco-{}-{}-{}",
            std::process::id(),
            unique,
            name
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, body).unwrap();
        path
    }

    #[test]
    fn loads_json_ecosystem() {
        let path = temp_file(
            "ecosystem.config.json",
            r#"{
                "apps": [
                    {"name": "api", "script": "./server.js", "instances": 2, "exec_mode": "cluster"},
                    {"name": "worker", "script": "./worker.js"}
                ]
            }"#,
        );
        let eco = Ecosystem::load(&path).unwrap();
        assert_eq!(eco.apps.len(), 2);
        assert!(eco.apps[0].script.ends_with("server.js"));
        assert_eq!(eco.apps[0].resolved_instances(), 2);
        assert_eq!(eco.select(&["worker".to_string()]).len(), 1);
    }

    #[test]
    fn loads_yaml_and_toml() {
        let yaml = temp_file(
            "ecosystem.config.yaml",
            "apps:\n  - name: y\n    script: ./y.py\n    max_memory_restart: 50M\n",
        );
        let eco = Ecosystem::load(&yaml).unwrap();
        assert_eq!(eco.apps[0].app_name(), "y");
        assert_eq!(eco.apps[0].max_memory_bytes(), Some(50 * 1024 * 1024));

        let toml = temp_file(
            "ecosystem.config.toml",
            "[[apps]]\nname = \"t\"\nscript = \"./t.sh\"\n",
        );
        let eco = Ecosystem::load(&toml).unwrap();
        assert_eq!(eco.apps[0].app_name(), "t");
    }

    #[test]
    fn rejects_missing_apps() {
        let path = temp_file("ecosystem.config.json", r#"{"deploy": {}}"#);
        assert!(Ecosystem::load(&path).is_err());
    }

    #[test]
    fn finds_default_file() {
        let path = temp_file("ecosystem.config.json", r#"{"apps":[{"script":"./a.js"}]}"#);
        let dir = path.parent().unwrap();
        let found = Ecosystem::find_in_dir(dir).unwrap();
        assert_eq!(found.file_name().unwrap(), "ecosystem.config.json");
    }
}

#[cfg(test)]
mod shell_tests {
    use super::*;

    #[test]
    fn a_shell_app_keeps_its_command_line() {
        let dir = std::env::temp_dir().join(format!(
            "ferrite-eco-shell-{}-{}",
            std::process::id(),
            crate::util::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ecosystem.config.json");

        std::fs::write(
            &path,
            r#"{"apps":[{"name":"api","script":"sh -c 'echo hi'","shell":true}]}"#,
        )
        .unwrap();
        let eco = Ecosystem::load(&path).unwrap();
        assert_eq!(eco.apps[0].script, "sh -c 'echo hi'");
        assert_eq!(
            eco.apps[0].cwd.as_deref(),
            Some(dir.to_string_lossy().as_ref())
        );

        // A normal script is still resolved against the file's directory.
        std::fs::write(&path, r#"{"apps":[{"name":"web","script":"./server.js"}]}"#).unwrap();
        let eco = Ecosystem::load(&path).unwrap();
        assert!(Path::new(&eco.apps[0].script).is_absolute());
        assert!(eco.apps[0].script.ends_with("server.js"));

        std::fs::remove_dir_all(&dir).ok();
    }
}
