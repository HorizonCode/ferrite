//! PM2-compatible deployment over SSH (`fe deploy`).
//!
//! Shells out to the system `ssh` and `git`; no SSH implementation here.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, anyhow};
use ferrite_proto::ecosystem::Ecosystem;
use serde_json::Value;

#[derive(Debug, Clone, Default)]
pub struct DeployTarget {
    pub user: String,
    pub host: Vec<String>,
    pub reference: String,
    pub repo: String,
    pub path: String,
    pub key: Option<String>,
    pub ssh_options: Option<String>,
    pub fetch: Option<String>,
    pub pre_setup: Option<String>,
    pub post_setup: Option<String>,
    pub pre_deploy: Option<String>,
    pub post_deploy: Option<String>,
    pub pre_deploy_local: Option<String>,
    pub env: BTreeMap<String, String>,
}

fn str_field(map: &serde_json::Map<String, Value>, key: &str) -> Option<String> {
    map.get(key).and_then(|v| match v {
        Value::String(s) => Some(s.clone()),
        Value::Null => None,
        other => Some(other.to_string()),
    })
}

pub fn parse_target(value: &Value) -> Result<DeployTarget> {
    let map = value
        .as_object()
        .ok_or_else(|| anyhow!("deploy entry must be an object"))?;
    let host = match map.get("host") {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|h| h.as_str().map(str::to_string))
            .collect(),
        _ => return Err(anyhow!("deploy entry is missing a `host`")),
    };
    let mut env = BTreeMap::new();
    if let Some(Value::Object(entries)) = map.get("env") {
        for (k, v) in entries {
            let text = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            env.insert(k.clone(), text);
        }
    }
    Ok(DeployTarget {
        user: str_field(map, "user").unwrap_or_else(|| "deploy".to_string()),
        host,
        reference: str_field(map, "ref").unwrap_or_else(|| "origin/master".to_string()),
        repo: str_field(map, "repo").ok_or_else(|| anyhow!("deploy entry is missing `repo`"))?,
        path: str_field(map, "path").ok_or_else(|| anyhow!("deploy entry is missing `path`"))?,
        key: str_field(map, "key"),
        ssh_options: str_field(map, "ssh_options"),
        fetch: str_field(map, "fetch"),
        pre_setup: str_field(map, "pre-setup"),
        post_setup: str_field(map, "post-setup"),
        pre_deploy: str_field(map, "pre-deploy"),
        post_deploy: str_field(map, "post-deploy"),
        pre_deploy_local: str_field(map, "pre-deploy-local"),
        env,
    })
}

pub fn targets(deploy: &Value) -> Result<BTreeMap<String, DeployTarget>> {
    let map = deploy
        .as_object()
        .ok_or_else(|| anyhow!("`deploy` must be an object of environments"))?;
    let mut out = BTreeMap::new();
    for (name, value) in map {
        out.insert(name.clone(), parse_target(value)?);
    }
    Ok(out)
}

fn shell_quote(input: &str) -> String {
    format!("'{}'", input.replace('\'', "'\\''"))
}

fn env_exports(target: &DeployTarget) -> String {
    target
        .env
        .iter()
        .map(|(k, v)| format!("export {}={}\n", k, shell_quote(v)))
        .collect()
}

fn remote_script(target: &DeployTarget, body: &str) -> String {
    format!("set -e\n{}\n{}\n", env_exports(target), body)
}

fn run_remote(target: &DeployTarget, host: &str, body: &str, capture: bool) -> Result<()> {
    let script = remote_script(target, body);
    let mut cmd = Command::new("ssh");
    if let Some(key) = &target.key {
        cmd.arg("-i").arg(key);
    }
    if let Some(options) = &target.ssh_options {
        // Passed through verbatim, so both `-o Key=Value` and `-p 2222` work.
        cmd.args(options.split_whitespace());
    }
    cmd.arg(format!("{}@{}", target.user, host));
    cmd.arg(format!("bash -lc {}", shell_quote(&script)));
    if capture {
        let output = cmd
            .output()
            .with_context(|| format!("cannot run ssh for {host}"))?;
        if !output.status.success() {
            return Err(anyhow!(
                "remote command failed on {host}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        print!("{}", String::from_utf8_lossy(&output.stdout));
    } else {
        let status = cmd
            .status()
            .with_context(|| format!("cannot run ssh for {host}"))?;
        if !status.success() {
            return Err(anyhow!("remote command failed on {host} (exit {status})"));
        }
    }
    Ok(())
}

fn run_local(command: &str) -> Result<()> {
    let status = Command::new("/bin/sh")
        .arg("-c")
        .arg(command)
        .status()
        .context("cannot run local command")?;
    if !status.success() {
        return Err(anyhow!("local command failed: {command}"));
    }
    Ok(())
}

pub fn run(ecosystem_path: &Path, env_name: &str, action: &[String], force: bool) -> Result<()> {
    let eco = Ecosystem::load(ecosystem_path)?;
    let deploy = eco
        .deploy
        .clone()
        .ok_or_else(|| anyhow!("{} has no `deploy` block", ecosystem_path.display()))?;
    let targets = targets(&deploy)?;
    let Some(target) = targets.get(env_name) else {
        let names: Vec<&String> = targets.keys().collect();
        return Err(anyhow!(
            "unknown deploy environment `{env_name}` (available: {})",
            names
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    };

    let verb = action.first().map(|s| s.as_str()).unwrap_or("update");
    if verb == "list" {
        for (name, t) in &targets {
            println!("{name}\t{}@{}\t{}", t.user, t.host.join(","), t.path);
        }
        return Ok(());
    }

    if let Some(local) = &target.pre_deploy_local {
        if verb != "setup" && verb != "curr" && verb != "prev" {
            run_local(local)?;
        }
    }

    for host in &target.host {
        println!("--> deploying to {host}");
        let body = match verb {
            "setup" => setup_script(target, force),
            "update" => update_script(target, force)?,
            "revert" => {
                let steps = action
                    .get(1)
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(1);
                revert_script(target, steps)
            }
            "curr" | "prev" => {
                let label = verb;
                run_remote(
                    target,
                    host,
                    &format!(
                        "cd {} && git rev-parse --short HEAD && git log -1 --pretty=%s && echo \"[{label}]\"",
                        target.path
                    ),
                    true,
                )?;
                continue;
            }
            "exec" => {
                let command = action[1..].join(" ");
                if command.trim().is_empty() {
                    return Err(anyhow!("`fe deploy ... exec` needs a command"));
                }
                format!("cd {}/current && {}\n", target.path, command)
            }
            "list" => continue,
            other => {
                return Err(anyhow!(
                    "unknown deploy command `{other}` (expected setup, update, revert, curr, prev, exec or list)"
                ));
            }
        };
        run_remote(target, host, &body, verb == "curr" || verb == "prev")?;
    }
    Ok(())
}

fn setup_script(target: &DeployTarget, force: bool) -> String {
    let mut script = format!(
        "mkdir -p {path}/shared {path}/source\n\
         if [ ! -d {path}/source/.git ]; then\n\
         \x20 if [ -n \"$(ls -A {path}/source 2>/dev/null)\" ]; then\n\
         \x20   echo 'source directory is not empty; use --force to re-clone' >&2; exit 1;\n\
         \x20 fi\n\
         \x20 git clone {repo} {path}/source\n\
         fi\n",
        path = target.path,
        repo = target.repo,
    );
    if force {
        script.push_str(&format!(
            "rm -rf {path}/source && git clone {repo} {path}/source\n",
            path = target.path,
            repo = target.repo
        ));
    }
    if let Some(pre) = &target.pre_setup {
        script.push_str(pre);
        script.push('\n');
    }
    script.push_str(&format!(
        "cd {path}/source && git fetch --all --tags\n",
        path = target.path
    ));
    if let Some(post) = &target.post_setup {
        script.push_str(post);
        script.push('\n');
    }
    script.push_str(&format!(
        "ln -sfn {path}/source {path}/current\n",
        path = target.path
    ));
    script
}

fn update_script(target: &DeployTarget, _force: bool) -> Result<String> {
    let fetch = target
        .fetch
        .clone()
        .unwrap_or_else(|| "git fetch --all".to_string());
    let mut script = format!(
        "cd {path}/source\n{fetch}\ngit checkout {ref} && git reset --hard {ref}\n",
        path = target.path,
        fetch = fetch,
        ref = target.reference,
    );
    if let Some(pre) = &target.pre_deploy {
        script.push_str(pre);
        script.push('\n');
    }
    script.push_str(&format!(
        "ln -sfn {path}/source {path}/current\ncd {path}/current\n",
        path = target.path
    ));
    if let Some(post) = &target.post_deploy {
        script.push_str(post);
        script.push('\n');
    }
    Ok(script)
}

fn revert_script(target: &DeployTarget, steps: u32) -> String {
    let mut script = format!(
        "cd {path}/source && git checkout HEAD~{steps} 2>/dev/null || git checkout HEAD~1\n\
         ln -sfn {path}/source {path}/current\n\
         cd {path}/current\n",
        path = target.path,
        steps = steps.max(1)
    );
    if let Some(post) = &target.post_deploy {
        script.push_str(post);
        script.push('\n');
    }
    script
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_deploy_block() {
        let value = json!({
            "production": {
                "user": "deploy",
                "host": ["1.2.3.4", "5.6.7.8"],
                "ref": "origin/main",
                "repo": "git@github.com:org/repo.git",
                "path": "/var/www/app",
                "post-deploy": "npm install && fe reload ecosystem.config.js --env production",
                "env": {"NODE_ENV": "production"}
            }
        });
        let map = targets(&value).unwrap();
        let target = map.get("production").unwrap();
        assert_eq!(target.host.len(), 2);
        assert_eq!(target.reference, "origin/main");
        assert_eq!(target.env.get("NODE_ENV").unwrap(), "production");
        assert!(target.pre_deploy.is_none());
    }

    #[test]
    fn update_script_runs_pre_and_post() {
        let target = DeployTarget {
            user: "deploy".into(),
            host: vec!["h".into()],
            reference: "origin/main".into(),
            repo: "r".into(),
            path: "/srv/app".into(),
            pre_deploy: Some("npm ci".into()),
            post_deploy: Some("fe reload".into()),
            ..Default::default()
        };
        let script = update_script(&target, false).unwrap();
        let pre = script.find("npm ci").unwrap();
        let link = script.find("ln -sfn").unwrap();
        let post = script.find("fe reload").unwrap();
        assert!(pre < link && link < post, "stage order wrong: {script}");
    }

    #[test]
    fn setup_clones_only_when_missing() {
        let target = DeployTarget {
            user: "u".into(),
            host: vec!["h".into()],
            reference: "origin/main".into(),
            repo: "git@example/repo".into(),
            path: "/srv/app".into(),
            ..Default::default()
        };
        let script = setup_script(&target, false);
        assert!(script.contains("git clone git@example/repo /srv/app/source"));
        assert!(script.contains("mkdir -p /srv/app/shared"));
    }

    #[test]
    fn missing_host_is_rejected() {
        assert!(parse_target(&json!({"repo": "r", "path": "p"})).is_err());
    }
}
