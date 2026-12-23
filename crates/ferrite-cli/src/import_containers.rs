//! Import existing Docker/Podman containers and Compose projects as apps.
//!
//! Ferrite cannot adopt a container it did not create, so a standalone
//! container is recreated: its definition is read with `inspect`, the source
//! container is removed, and Ferrite starts an app with the same settings. A
//! Compose project is imported as a Compose app, so `compose up` adopts its
//! running containers without a removal.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail};
use ferrite_api::Client;
use ferrite_proto::compose::COMPOSE_FILES;
use ferrite_proto::config::{ComposeSpec, ContainerSpec, StartOptions};
use ferrite_proto::paths::Paths;
use ferrite_proto::util::now_ms;
use serde_json::Value;

use crate::Global;
use crate::commands::connect;
use crate::render;

/// Engine binaries tried, in order, when `--engine` is omitted.
const ENGINES: [&str; 3] = ["docker", "podman", "nerdctl"];

/// One container read from `<engine> inspect`.
#[derive(Debug)]
struct Source {
    id: String,
    name: String,
    running: bool,
    spec: ContainerSpec,
    compose: Option<ComposeSource>,
}

#[derive(Debug)]
struct ComposeSource {
    project: String,
    file: Option<PathBuf>,
    working_dir: Option<String>,
}

/// An app ready to start, plus the source containers it replaces.
#[derive(Debug)]
struct Imported {
    options: StartOptions,
    remove: Vec<String>,
    detail: String,
}

fn run_engine(engine: &str, args: &[&str]) -> Result<std::process::Output> {
    let output = Command::new(engine)
        .args(args)
        .output()
        .with_context(|| format!("cannot run `{engine}` (is it installed?)"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let text = stderr.trim();
        bail!(
            "`{engine} {}` failed: {}",
            args.join(" "),
            if text.is_empty() {
                output.status.to_string()
            } else {
                text.to_string()
            }
        );
    }
    Ok(output)
}

fn detect_engine() -> Result<String> {
    for engine in ENGINES {
        let found = Command::new(engine)
            .arg("--version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false);
        if found {
            return Ok(engine.to_string());
        }
    }
    bail!("no container engine found: install docker or podman, or pass `--engine`")
}

fn list_ids(engine: &str, all: bool) -> Result<Vec<String>> {
    let mut args = vec!["ps", "-q", "--no-trunc"];
    if all {
        args.insert(1, "-a");
    }
    let output = run_engine(engine, &args)?;
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect())
}

fn inspect(engine: &str, ids: &[String]) -> Result<Vec<Value>> {
    let mut values = Vec::new();
    for chunk in ids.chunks(100) {
        let mut args = vec!["inspect"];
        args.extend(chunk.iter().map(String::as_str));
        let output = run_engine(engine, &args)?;
        let parsed: Value =
            serde_json::from_slice(&output.stdout).context("cannot parse engine inspect output")?;
        let items = parsed
            .as_array()
            .ok_or_else(|| anyhow!("engine inspect did not return an array"))?;
        values.extend(items.iter().cloned());
    }
    Ok(values)
}

fn label(labels: Option<&serde_json::Map<String, Value>>, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        labels
            .and_then(|map| map.get(*key))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    })
}

fn env_map(value: &Value) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    if let Some(items) = value["Config"]["Env"].as_array() {
        for item in items.iter().filter_map(Value::as_str) {
            if let Some((key, val)) = item.split_once('=') {
                env.insert(key.to_string(), val.to_string());
            }
        }
    }
    env
}

fn ports(value: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let Some(bindings) = value["HostConfig"]["PortBindings"].as_object() else {
        return out;
    };
    let mut keys: Vec<&String> = bindings.keys().collect();
    keys.sort();
    for key in keys {
        let Some(list) = bindings[key].as_array() else {
            continue;
        };
        let (container, proto) = match key.split_once('/') {
            Some((container, proto)) => (container, proto),
            None => (key.as_str(), "tcp"),
        };
        for binding in list {
            let host = binding["HostPort"].as_str().unwrap_or("").trim();
            if host.is_empty() {
                continue;
            }
            let ip = binding["HostIp"].as_str().unwrap_or("").trim();
            let container = if proto == "tcp" {
                container.to_string()
            } else {
                format!("{container}/{proto}")
            };
            let text = if ip.is_empty() || ip == "0.0.0.0" || ip == "::" {
                format!("{host}:{container}")
            } else {
                format!("{ip}:{host}:{container}")
            };
            if !out.contains(&text) {
                out.push(text);
            }
        }
    }
    out
}

fn volumes(value: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let Some(mounts) = value["Mounts"].as_array() else {
        return out;
    };
    for mount in mounts {
        let source = match mount["Type"].as_str().unwrap_or("") {
            "volume" => mount["Name"].as_str(),
            "bind" => mount["Source"].as_str(),
            _ => None,
        };
        let destination = mount["Destination"].as_str().unwrap_or("").trim();
        let Some(source) = source.map(str::trim).filter(|source| !source.is_empty()) else {
            continue;
        };
        if destination.is_empty() {
            continue;
        }
        let read_only = !mount["RW"].as_bool().unwrap_or(true);
        let text = if read_only {
            format!("{source}:{destination}:ro")
        } else {
            format!("{source}:{destination}")
        };
        if !out.contains(&text) {
            out.push(text);
        }
    }
    out
}

fn network(value: &Value) -> Option<String> {
    let mode = value["HostConfig"]["NetworkMode"]
        .as_str()
        .unwrap_or("")
        .trim();
    if mode.is_empty() || mode == "default" || mode == "bridge" || mode.starts_with("container:") {
        None
    } else {
        Some(mode.to_string())
    }
}

fn container_spec(value: &Value, engine: &str) -> ContainerSpec {
    let config = &value["Config"];
    let name = value["Name"].as_str().unwrap_or("").trim_start_matches('/');
    // A container spec has no per-member env field, so keep the source env as
    // `run` flags. `HOSTNAME` is left out: the new container gets its own.
    let mut extra_args = Vec::new();
    for (key, val) in env_map(value) {
        if key == "HOSTNAME" {
            continue;
        }
        extra_args.push("-e".to_string());
        extra_args.push(format!("{key}={val}"));
    }
    ContainerSpec {
        image: config["Image"].as_str().unwrap_or("").to_string(),
        engine: Some(engine.to_string()),
        name: Some(name.to_string()).filter(|name| !name.is_empty()),
        command: config["Cmd"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        ports: ports(value),
        volumes: volumes(value),
        network: network(value),
        pull: None,
        workdir: config["WorkingDir"]
            .as_str()
            .map(str::trim)
            .filter(|dir| !dir.is_empty())
            .map(str::to_string),
        user: config["User"]
            .as_str()
            .map(str::trim)
            .filter(|user| !user.is_empty())
            .map(str::to_string),
        healthcheck: config["Healthcheck"]["Test"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .filter(|items| !items.is_empty() && items[0] != "NONE")
            .map(|items| {
                if items[0] == "CMD" || items[0] == "CMD-SHELL" {
                    items[1..].join(" ")
                } else {
                    items.join(" ")
                }
            }),
        health_interval: None,
        // Limits come from the host config; bytes and nanocpus are valid
        // values for `--memory` and `--cpus`.
        memory: value["HostConfig"]["Memory"]
            .as_u64()
            .filter(|limit| *limit > 0)
            .map(|limit| limit.to_string()),
        cpus: value["HostConfig"]["NanoCpus"]
            .as_u64()
            .filter(|limit| *limit > 0)
            .map(|limit| format!("{:.2}", limit as f64 / 1e9)),
        depends_on: Vec::new(),
        extra_args,
    }
}

fn compose_source(labels: Option<&serde_json::Map<String, Value>>) -> Option<ComposeSource> {
    let keys = ["com.docker.compose.project", "io.podman.compose.project"];
    let project = label(labels, &keys)?;
    let config = label(
        labels,
        &[
            "com.docker.compose.project.config_files",
            "io.podman.compose.project.config_files",
        ],
    );
    let working_dir = label(
        labels,
        &[
            "com.docker.compose.project.working_dir",
            "io.podman.compose.project.working_dir",
        ],
    );
    let file = config
        .as_deref()
        .and_then(|list| {
            list.split(',')
                .map(str::trim)
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)
                .find(|path| path.is_file())
        })
        .or_else(|| {
            working_dir.as_deref().and_then(|dir| {
                COMPOSE_FILES
                    .iter()
                    .map(|name| Path::new(dir).join(name))
                    .find(|path| path.is_file())
            })
        });
    Some(ComposeSource {
        project,
        file,
        working_dir,
    })
}

fn parse_source(value: &Value, engine: &str) -> Result<Option<Source>> {
    let id = value["Id"].as_str().unwrap_or("").trim();
    if id.is_empty() {
        return Ok(None);
    }
    let labels = value["Config"]["Labels"].as_object();
    let managed = labels.is_some_and(|map| map.keys().any(|key| key.starts_with("ferrite.")));
    if managed {
        return Ok(None);
    }
    let one_off = label(labels, &["com.docker.compose.oneoff"]).as_deref() == Some("True");
    if one_off {
        return Ok(None);
    }
    let image = value["Config"]["Image"].as_str().unwrap_or("").trim();
    if image.is_empty() {
        bail!("container {id} has no image");
    }
    let name = value["Name"]
        .as_str()
        .unwrap_or("")
        .trim_start_matches('/')
        .to_string();
    Ok(Some(Source {
        id: id.to_string(),
        name,
        running: value["State"]["Running"].as_bool().unwrap_or(false),
        spec: container_spec(value, engine),
        compose: compose_source(labels),
    }))
}

fn unique_name(base: &str, used: &mut BTreeSet<String>) -> String {
    let base = if base.trim().is_empty() {
        "container"
    } else {
        base.trim()
    };
    if used.insert(base.to_string()) {
        return base.to_string();
    }
    let mut suffix = 2u64;
    loop {
        let candidate = format!("{base}-{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

fn plan(engine: &str, sources: Vec<Source>) -> (Vec<Imported>, Vec<String>) {
    let mut warnings = Vec::new();
    let mut projects: BTreeMap<String, Vec<Source>> = BTreeMap::new();
    let mut standalone = Vec::new();
    for source in sources {
        match &source.compose {
            Some(compose) => projects
                .entry(compose.project.clone())
                .or_default()
                .push(source),
            None => standalone.push(source),
        }
    }

    let mut out = Vec::new();
    for (project, members) in projects {
        let compose = members[0]
            .compose
            .as_ref()
            .expect("a project group always has one member");
        let running = members.iter().filter(|member| member.running).count();
        if let Some(file) = &compose.file {
            let mut options = StartOptions::new("");
            options.name = Some(project.clone());
            options.cwd = compose.working_dir.clone();
            options.compose = Some(ComposeSpec {
                file: file.to_string_lossy().to_string(),
                project: Some(project.clone()),
                engine: Some(engine.to_string()),
                ..Default::default()
            });
            out.push(Imported {
                options,
                remove: Vec::new(),
                detail: format!(
                    "compose project, {} container(s), {running} running",
                    members.len()
                ),
            });
        } else {
            warnings.push(format!(
                "Compose project `{project}` has no readable compose file; importing its containers as a group"
            ));
            let mut options = StartOptions::new("");
            options.name = Some(project.clone());
            options.containers = members.iter().map(|member| member.spec.clone()).collect();
            out.push(Imported {
                options,
                remove: members.iter().map(|member| member.id.clone()).collect(),
                detail: format!("group, {} container(s), {running} running", members.len()),
            });
        }
    }

    for source in standalone {
        let mut options = StartOptions::new("");
        options.name = Some(source.name.clone());
        options.containers = vec![source.spec.clone()];
        out.push(Imported {
            options,
            remove: vec![source.id.clone()],
            detail: format!(
                "container, {}",
                if source.running { "running" } else { "stopped" }
            ),
        });
    }

    let mut used = BTreeSet::new();
    for imported in &mut out {
        let base = imported.options.name.clone().unwrap_or_default();
        imported.options.name = Some(unique_name(&base, &mut used));
    }
    (out, warnings)
}

fn remove_containers(engine: &str, ids: &[String]) -> Result<()> {
    for chunk in ids.chunks(50) {
        let mut args = vec!["rm", "-f"];
        args.extend(chunk.iter().map(String::as_str));
        run_engine(engine, &args)?;
    }
    Ok(())
}

fn write_backup(apps: &[Imported]) -> Result<PathBuf> {
    let paths = Paths::new();
    paths.ensure()?;
    let path = paths
        .home()
        .join(format!("import-containers-{}.json", now_ms()));
    let document = serde_json::json!({
        "apps": apps.iter().map(|app| &app.options).collect::<Vec<_>>(),
    });
    std::fs::write(&path, serde_json::to_string_pretty(&document)? + "\n")
        .with_context(|| format!("cannot write {}", path.display()))?;
    // The definitions can hold environment secrets; keep the file private.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(path)
}

/// Import every existing container of the selected engine. A Compose project
/// becomes a Compose app; any other container becomes a container app.
pub async fn run(
    engine: Option<String>,
    all: bool,
    force: bool,
    dry_run: bool,
    only: Vec<String>,
    global: &Global,
) -> Result<()> {
    let color = global.color();
    let engine = match engine {
        Some(engine) if !engine.trim().is_empty() => engine,
        Some(_) => bail!("`--engine` cannot be empty"),
        None => detect_engine()?,
    };

    let ids = list_ids(&engine, all)?;
    if ids.is_empty() {
        if !global.silent {
            render::hint(&format!("no containers found with `{engine}`"), color);
        }
        return Ok(());
    }
    let values = inspect(&engine, &ids)?;
    let mut sources = Vec::new();
    for value in &values {
        match parse_source(value, &engine) {
            Ok(Some(source)) => sources.push(source),
            Ok(None) => {}
            Err(error) => {
                if !global.silent {
                    render::warn(error.to_string(), color);
                }
            }
        }
    }
    if sources.is_empty() {
        if !global.silent {
            render::hint(
                &format!("no importable containers found with `{engine}`"),
                color,
            );
        }
        return Ok(());
    }

    let (mut apps, warnings) = plan(&engine, sources);
    let only = crate::commands::split_only(&only);
    if !only.is_empty() {
        apps.retain(|app| only.iter().any(|name| name == &app.options.app_name()));
        if apps.is_empty() {
            bail!("no containers matched --only");
        }
    }
    for warning in &warnings {
        if !global.silent {
            render::warn(warning, color);
        }
    }
    for app in &mut apps {
        if let Some(namespace) = &global.namespace {
            app.options.namespace = namespace.clone();
        }
        for warning in app.options.normalize() {
            if !global.silent {
                render::warn(warning, color);
            }
        }
    }

    let mut client = if dry_run {
        Client::connect_existing().await.ok()
    } else {
        Some(connect(global).await?)
    };
    let existing = match client.as_mut() {
        Some(client) if !dry_run => client.list_with_modules(true).await?,
        Some(client) => client.list_with_modules(true).await.unwrap_or_default(),
        None => Vec::new(),
    };

    if dry_run && !global.silent {
        render::note(format!("dry run: {engine}"), color);
        if all {
            println!("  including stopped containers");
        }
        if client.is_none() {
            println!("  daemon not running: existing apps were not checked");
        }
    }

    let mut to_import = Vec::new();
    let mut replace = Vec::new();
    let mut skipped = 0usize;
    let mut would_import = 0usize;
    for app in apps {
        let name = app.options.app_name();
        let conflict = existing.iter().any(|record| record.name == name);
        if dry_run {
            if !global.silent {
                let note = if conflict && !force {
                    " [already managed]"
                } else {
                    ""
                };
                println!("  {name} - {}{note}", app.detail);
                for container in &app.options.containers {
                    for spec in &container.ports {
                        if let Some(port) = crate::commands::host_port(spec) {
                            crate::commands::warn_port_in_use(port, color);
                        }
                    }
                }
            }
            if conflict && !force {
                skipped += 1;
            } else {
                would_import += 1;
            }
            continue;
        }
        if conflict {
            if !force {
                skipped += 1;
                if !global.silent {
                    render::warn(format!("`{name}` is already managed, skipped"), color);
                }
                continue;
            }
            replace.push(name.clone());
        }
        to_import.push(app);
    }

    if dry_run {
        if !global.silent {
            render::hint(
                &format!(
                    "dry run: {would_import} app(s) would be imported, {skipped} already managed; nothing was removed or started"
                ),
                color,
            );
        }
        return Ok(());
    }

    if to_import.is_empty() {
        if !global.silent {
            render::hint(
                &format!("imported 0 app(s) from {engine} ({skipped} already managed)"),
                color,
            );
        }
        return Ok(());
    }

    let remove_ids: Vec<String> = to_import
        .iter()
        .flat_map(|app| app.remove.iter().cloned())
        .collect();
    let backup = if remove_ids.is_empty() {
        None
    } else {
        Some(write_backup(&to_import)?)
    };

    // Replace managed apps only after the definitions are safe on disk.
    if !replace.is_empty() {
        if let Some(client) = client.as_mut() {
            client.delete(replace, true, false).await?;
        }
    }

    if !remove_ids.is_empty() {
        if let Err(error) = remove_containers(&engine, &remove_ids) {
            return Err(error.context(match &backup {
                Some(path) => format!(
                    "some source containers were not removed; their definitions are saved in {}",
                    path.display()
                ),
                None => "cannot remove the source containers".to_string(),
            }));
        }
    }

    let count = to_import.len();
    let options: Vec<StartOptions> = to_import.into_iter().map(|app| app.options).collect();
    let records = client
        .as_mut()
        .expect("a non-dry-run import has a daemon client")
        .start(options, None, Vec::new(), false)
        .await
        .with_context(|| match &backup {
            Some(path) => format!("the app definitions are saved in {}", path.display()),
            None => "cannot start the imported apps".to_string(),
        })?;
    if !global.silent {
        render::started(&records, color);
        render::done(format!("imported {count} app(s) from {engine}"), color);
        if let Some(path) = backup {
            render::hint(&format!("definitions saved in {}", path.display()), color);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn container(id: &str, name: &str, image: &str) -> Value {
        json!({
            "Id": id,
            "Name": format!("/{name}"),
            "State": { "Running": true },
            "Config": {
                "Image": image,
                "Cmd": ["nginx", "-g", "daemon off;"],
                "Env": ["TZ=UTC", "MODE=prod"],
                "WorkingDir": "/srv",
                "User": "www",
                "Labels": {}
            },
            "HostConfig": {
                "NetworkMode": "app-net",
                "PortBindings": {
                    "80/tcp": [{ "HostIp": "127.0.0.1", "HostPort": "8080" }]
                }
            },
            "Mounts": [
                { "Type": "volume", "Name": "web-data", "Destination": "/data", "RW": true },
                { "Type": "bind", "Source": "/srv/conf", "Destination": "/etc/conf", "RW": false }
            ]
        })
    }

    fn source(value: Value) -> Source {
        parse_source(&value, "docker").unwrap().unwrap()
    }

    fn source_with(value: Value, engine: &str) -> Source {
        parse_source(&value, engine).unwrap().unwrap()
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ferrite-import-{tag}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn inspect_fields_become_a_container_spec() {
        let parsed = source(container("abc", "web", "nginx:1.27"));
        assert_eq!(parsed.spec.image, "nginx:1.27");
        assert_eq!(parsed.spec.name.as_deref(), Some("web"));
        assert_eq!(parsed.spec.command, ["nginx", "-g", "daemon off;"]);
        assert_eq!(parsed.spec.ports, ["127.0.0.1:8080:80"]);
        assert_eq!(
            parsed.spec.volumes,
            ["web-data:/data", "/srv/conf:/etc/conf:ro"]
        );
        assert_eq!(parsed.spec.network.as_deref(), Some("app-net"));
        assert_eq!(parsed.spec.workdir.as_deref(), Some("/srv"));
        assert_eq!(parsed.spec.user.as_deref(), Some("www"));
        assert!(
            parsed
                .spec
                .extra_args
                .windows(2)
                .any(|pair| pair == ["-e", "TZ=UTC"])
        );
        assert!(
            parsed
                .spec
                .extra_args
                .windows(2)
                .any(|pair| pair == ["-e", "MODE=prod"])
        );
    }

    #[test]
    fn ferrite_and_one_off_containers_are_skipped() {
        let mut managed = container("a", "fe-web", "nginx");
        managed["Config"]["Labels"]["ferrite.managed"] = json!("true");
        assert!(parse_source(&managed, "docker").unwrap().is_none());

        let mut one_off = container("b", "run-once", "alpine");
        one_off["Config"]["Labels"]["com.docker.compose.project"] = json!("shop");
        one_off["Config"]["Labels"]["com.docker.compose.oneoff"] = json!("True");
        assert!(parse_source(&one_off, "docker").unwrap().is_none());
    }

    #[test]
    fn compose_project_with_a_file_becomes_a_compose_app() {
        let dir = temp_dir("compose");
        let file = dir.join("compose.yaml");
        std::fs::write(&file, "services: {}\n").unwrap();
        let mut web = container("a", "shop-web-1", "nginx");
        web["Config"]["Labels"] = json!({
            "com.docker.compose.project": "shop",
            "com.docker.compose.project.config_files": file,
            "com.docker.compose.project.working_dir": dir,
        });
        let mut db = container("b", "shop-db-1", "postgres:17");
        db["Config"]["Labels"] = json!({
            "com.docker.compose.project": "shop",
            "com.docker.compose.project.config_files": file,
            "com.docker.compose.project.working_dir": dir,
        });

        let (apps, warnings) = plan("docker", vec![source(web), source(db)]);
        assert!(warnings.is_empty());
        assert_eq!(apps.len(), 1);
        let app = &apps[0];
        assert_eq!(app.options.name.as_deref(), Some("shop"));
        assert!(app.remove.is_empty());
        let compose = app.options.compose.as_ref().unwrap();
        assert_eq!(compose.project.as_deref(), Some("shop"));
        assert_eq!(compose.engine.as_deref(), Some("docker"));
        assert_eq!(compose.file, file.to_string_lossy());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn compose_project_without_a_file_becomes_a_group() {
        let mut web = container("a", "shop-web-1", "nginx");
        web["Config"]["Labels"] = json!({ "com.docker.compose.project": "shop" });
        let mut db = container("b", "shop-db-1", "postgres:17");
        db["Config"]["Labels"] = json!({ "com.docker.compose.project": "shop" });

        let (apps, warnings) = plan(
            "podman",
            vec![source_with(web, "podman"), source_with(db, "podman")],
        );
        assert_eq!(warnings.len(), 1);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].options.containers.len(), 2);
        assert_eq!(apps[0].remove, ["a", "b"]);
        assert_eq!(
            apps[0].options.containers[0].engine.as_deref(),
            Some("podman")
        );
    }

    #[test]
    fn clashing_names_get_a_suffix() {
        let mut compose = container("a", "web-1", "nginx");
        compose["Config"]["Labels"] = json!({ "com.docker.compose.project": "web" });
        let standalone = container("b", "web", "nginx");
        let (apps, _) = plan("docker", vec![source(compose), source(standalone)]);
        let names: Vec<&str> = apps
            .iter()
            .filter_map(|app| app.options.name.as_deref())
            .collect();
        assert_eq!(names, ["web", "web-2"]);
    }
}
