//! Container apps, container groups and Compose files.
//!
//! One app owns either a list of containers (a group) or a Compose project.
//! Ferrite runs the engine in the foreground, so the existing supervisor owns
//! logs, restart policy, exit codes and stop ordering.

use std::collections::BTreeMap;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use ferrite_proto::compose::COMPOSE_FILES;
use ferrite_proto::config::{ContainerSpec, StartOptions, image_name};
use ferrite_proto::util::sanitize_name;

use crate::proc;

/// Engines tried, in order, when no engine is configured.
pub const ENGINES: [&str; 3] = ["docker", "podman", "nerdctl"];

/// An engine command that never opens a console window on Windows.
fn engine_command(program: &str) -> tokio::process::Command {
    let cmd = tokio::process::Command::new(program);
    #[cfg(windows)]
    let mut cmd = cmd;
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// One supervised container.
#[derive(Clone, Debug)]
pub struct Runtime {
    pub engine: String,
    pub name: String,
    /// Logical member name inside the app (`valkey`, `server`, ...).
    pub member: String,
}

/// One supervised Compose project.
#[derive(Clone, Debug)]
pub struct ComposeRuntime {
    pub engine: String,
    pub file: PathBuf,
    pub cwd: PathBuf,
    pub project: Option<String>,
    pub down_args: Vec<String>,
    pub services: Vec<String>,
}

fn resolve_engine(explicit: Option<&str>) -> Result<String, String> {
    if let Some(explicit) = explicit.map(str::trim).filter(|value| !value.is_empty()) {
        if proc::which(explicit).is_none() {
            return Err(format!(
                "container engine `{explicit}` was not found on PATH"
            ));
        }
        return Ok(explicit.to_string());
    }
    for candidate in ENGINES {
        if proc::which(candidate).is_some() {
            return Ok(candidate.to_string());
        }
    }
    Err(
        "no container engine found: install docker, podman or nerdctl, or set `container.engine`"
            .to_string(),
    )
}

pub fn engine(spec: &ContainerSpec) -> Result<String, String> {
    resolve_engine(spec.engine.as_deref())
}

/// Names of the members of a group, in declaration order. A member without an
/// explicit `name` is named after its image; duplicates get a numeric suffix.
pub fn member_names(opts: &StartOptions) -> Vec<String> {
    let mut used: HashSet<String> = HashSet::new();
    opts.containers
        .iter()
        .enumerate()
        .map(|(index, spec)| {
            let base = spec
                .name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| image_name(&spec.image));
            let base = if base.trim().is_empty() {
                format!("container-{index}")
            } else {
                base
            };
            let mut name = base.clone();
            let mut suffix = 1;
            while used.contains(&name) {
                name = format!("{base}-{suffix}");
                suffix += 1;
            }
            used.insert(name.clone());
            name
        })
        .collect()
}

/// Start order: dependencies first. Returns member indices.
pub fn order(opts: &StartOptions) -> Result<Vec<usize>, String> {
    let names = member_names(opts);
    let position: HashMap<&str, usize> = names
        .iter()
        .enumerate()
        .map(|(index, name)| (name.as_str(), index))
        .collect();
    let mut state = vec![0u8; names.len()];
    let mut out = Vec::with_capacity(names.len());
    for index in 0..names.len() {
        visit(opts, &position, &mut state, &mut out, index)?;
    }
    Ok(out)
}

fn visit(
    opts: &StartOptions,
    position: &HashMap<&str, usize>,
    state: &mut [u8],
    out: &mut Vec<usize>,
    index: usize,
) -> Result<(), String> {
    match state[index] {
        2 => return Ok(()),
        1 => {
            return Err(format!(
                "dependency cycle between group members around `{}`",
                member_label(opts, index)
            ));
        }
        _ => {}
    }
    state[index] = 1;
    for dependency in &opts.containers[index].depends_on {
        let Some(dep) = position.get(dependency.as_str()).copied() else {
            return Err(format!(
                "member `{}` depends on `{dependency}`, which is not in the group",
                member_label(opts, index)
            ));
        };
        visit(opts, position, state, out, dep)?;
    }
    state[index] = 2;
    out.push(index);
    Ok(())
}

fn member_label(opts: &StartOptions, index: usize) -> String {
    member_names(opts)
        .get(index)
        .cloned()
        .unwrap_or_else(|| format!("container {index}"))
}

/// Fail fast for unusable container or Compose apps, before the app is
/// registered.
pub fn validate(opts: &StartOptions, cwd: &Path) -> Result<(), String> {
    if opts.is_container() && opts.compose.is_some() {
        return Err("an app cannot use both `containers` and `compose`".to_string());
    }
    if opts.is_container() {
        for (index, spec) in opts.containers.iter().enumerate() {
            if spec.image.trim().is_empty() {
                return Err(format!("container #{index} has no `image`"));
            }
            engine(spec)?;
        }
        order(opts)?;
    }
    if let Some(spec) = &opts.compose {
        let explicit = spec.file.trim();
        if explicit.is_empty() {
            return Err("compose app has no `file`".to_string());
        }
        compose_file(opts, cwd)?;
        resolve_engine(spec.engine.as_deref())?;
    }
    Ok(())
}

/// Container name: the configured `name`, or a name derived from the app and
/// the member.
pub fn container_name(opts: &StartOptions, id: i64, index: usize) -> String {
    let spec = &opts.containers[index];
    if let Some(name) = spec
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
    {
        return name.to_string();
    }
    if opts.containers.len() == 1 {
        format!("fe-{id}-{}", sanitize_name(&opts.app_name()))
    } else {
        // The app label already names the group; the id keeps members unique.
        format!("fe-{id}-{}", sanitize_name(&member_label(opts, index)))
    }
}

/// Build the `run` invocation for one member.
/// A trimmed, non-empty option value.
fn flag(value: &Option<String>) -> Option<&str> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

pub fn run_args(
    opts: &StartOptions,
    id: i64,
    index: usize,
    env: &BTreeMap<String, String>,
) -> Result<(String, Vec<String>), String> {
    let spec = opts
        .containers
        .get(index)
        .ok_or_else(|| format!("group member {index} does not exist"))?;
    let image = spec.image.trim();
    if image.is_empty() {
        return Err("container app has no `image`".to_string());
    }
    let engine = engine(spec)?;
    let name = container_name(opts, id, index);
    let member = member_label(opts, index);

    let mut args = vec![
        "run".to_string(),
        "--rm".to_string(),
        // Keep stdin open so `fe send` can write a line into the container.
        "-i".to_string(),
        "--name".to_string(),
        name,
        "--label".to_string(),
        "ferrite.managed=true".to_string(),
        "--label".to_string(),
        format!("ferrite.id={id}"),
        "--label".to_string(),
        format!("ferrite.name={}", opts.app_name()),
        "--label".to_string(),
        format!("ferrite.member={member}"),
    ];
    if let Some(pull) = spec
        .pull
        .as_deref()
        .map(str::trim)
        .filter(|pull| !pull.is_empty())
    {
        args.push("--pull".to_string());
        args.push(pull.to_string());
    }
    for (key, value) in env {
        args.push("-e".to_string());
        args.push(format!("{key}={value}"));
    }
    for port in &spec.ports {
        args.push("-p".to_string());
        args.push(port.clone());
    }
    for volume in &spec.volumes {
        args.push("-v".to_string());
        args.push(volume.clone());
    }
    if let Some(network) = spec
        .network
        .as_deref()
        .map(str::trim)
        .filter(|network| !network.is_empty())
    {
        args.push("--network".to_string());
        args.push(network.to_string());
    }
    if let Some(workdir) = spec
        .workdir
        .as_deref()
        .map(str::trim)
        .filter(|workdir| !workdir.is_empty())
    {
        args.push("-w".to_string());
        args.push(workdir.to_string());
    }
    if let Some(user) = spec
        .user
        .as_deref()
        .map(str::trim)
        .filter(|user| !user.is_empty())
    {
        args.push("--user".to_string());
        args.push(user.to_string());
    }
    if let Some(healthcheck) = flag(&spec.healthcheck) {
        args.push("--health-cmd".to_string());
        args.push(healthcheck.to_string());
    }
    if let Some(interval) = flag(&spec.health_interval) {
        args.push("--health-interval".to_string());
        args.push(interval.to_string());
    }
    if let Some(memory) = flag(&spec.memory) {
        args.push("--memory".to_string());
        args.push(memory.to_string());
    }
    if let Some(cpus) = flag(&spec.cpus) {
        args.push("--cpus".to_string());
        args.push(cpus.to_string());
    }
    args.extend(spec.extra_args.iter().cloned());
    args.push(image.to_string());
    // `container.command` wins; `fe start --image ... -- <cmd>` uses `args`.
    if spec.command.is_empty() {
        args.extend(opts.args.iter().cloned());
    } else {
        args.extend(spec.command.iter().cloned());
    }
    Ok((engine, args))
}

/// Force-remove a container, ignoring "not found" and engine errors.
pub async fn remove(engine: &str, name: &str) {
    let _ = engine_command(engine)
        .args(["rm", "-f", name])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
}

/// Force-remove a container and its anonymous volumes.
async fn remove_with_volumes(engine: &str, name: &str) {
    let _ = engine_command(engine)
        .args(["rm", "-f", "-v", name])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
}

/// Remove a named volume, ignoring a missing volume and engine errors.
async fn remove_volume(engine: &str, volume: &str) {
    let _ = engine_command(engine)
        .args(["volume", "rm", "-f", volume])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
}

/// Remove every container of the app from the engine, including containers
/// left behind by an earlier stop or a killed daemon. With `volumes`, named
/// volumes of the app are removed too.
pub async fn remove_all(opts: &StartOptions, id: i64, cwd: &Path, volumes: bool) {
    if opts.is_container() {
        for index in 0..opts.containers.len() {
            if let Ok(engine) = engine(&opts.containers[index]) {
                let name = container_name(opts, id, index);
                if volumes {
                    remove_with_volumes(&engine, &name).await;
                    for volume in &opts.containers[index].volumes {
                        if let Some(volume) = named_volume(volume) {
                            remove_volume(&engine, volume).await;
                        }
                    }
                } else {
                    remove(&engine, &name).await;
                }
            }
        }
    } else if opts.is_compose() {
        if let Ok((_, _, runtime)) = compose_up_args(opts, cwd) {
            compose_down_with(&runtime, volumes).await;
        }
    }
}

/// The source of `src:dst` when it names a Docker volume rather than a path.
fn named_volume(spec: &str) -> Option<&str> {
    let source = spec.split(':').next()?.trim();
    if source.is_empty()
        || source.starts_with('/')
        || source.starts_with('.')
        || source.starts_with('~')
        || source.contains('/')
        || source.contains('\\')
        || (source.len() == 1 && source.chars().all(|c| c.is_ascii_alphabetic()))
    {
        return None;
    }
    Some(source)
}

/// True when the engine reports the container as running.
pub async fn running(engine: &str, name: &str) -> bool {
    let output = engine_command(engine)
        .args(["inspect", "--format", "{{.State.Running}}", name])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .await;
    match output {
        Ok(output) if output.status.success() => {
            String::from_utf8_lossy(&output.stdout).trim() == "true"
        }
        _ => false,
    }
}

/// True when every container of the project is running.
pub async fn compose_running(runtime: &ComposeRuntime) -> bool {
    let mut args = compose_base_args(runtime);
    args.push("ps".to_string());
    args.push("-q".to_string());
    let output = engine_command(&runtime.engine)
        .args(&args)
        .current_dir(&runtime.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .await;
    let Ok(output) = output else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let ids: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect();
    if ids.is_empty() {
        return false;
    }
    for id in ids {
        if !running(&runtime.engine, &id).await {
            return false;
        }
    }
    true
}

/// One CPU/memory sample for a running container.
pub async fn stats(engine: &str, name: &str) -> Option<(f64, u64)> {
    let output = engine_command(engine)
        .args([
            "stats",
            "--no-stream",
            "--format",
            "{{.CPUPerc}}\t{{.MemUsage}}",
            name,
        ])
        .stdin(Stdio::null())
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_stats(&String::from_utf8_lossy(&output.stdout))
}

/// Resolve the Compose file: `compose.file`, or the first known file in `cwd`.
pub fn compose_file(opts: &StartOptions, cwd: &Path) -> Result<PathBuf, String> {
    let spec = opts
        .compose
        .as_ref()
        .ok_or_else(|| "app is not a compose project".to_string())?;
    let explicit = spec.file.trim();
    let candidate = ferrite_proto::util::resolve_path(cwd, explicit);
    if candidate.is_file() {
        return Ok(candidate);
    }
    if !explicit.is_empty() {
        // A directory means "find the file there".
        if candidate.is_dir() {
            for name in COMPOSE_FILES {
                let path = candidate.join(name);
                if path.is_file() {
                    return Ok(path);
                }
            }
        }
        return Err(format!(
            "compose file `{explicit}` was not found in {}",
            cwd.display()
        ));
    }
    for name in COMPOSE_FILES {
        let path = cwd.join(name);
        if path.is_file() {
            return Ok(path);
        }
    }
    Err(format!(
        "no compose file found in {} (looked for {})",
        cwd.display(),
        COMPOSE_FILES.join(", ")
    ))
}

/// Build the `compose up` invocation and the runtime used for cleanup.
pub fn compose_up_args(
    opts: &StartOptions,
    cwd: &Path,
) -> Result<(String, Vec<String>, ComposeRuntime), String> {
    let spec = opts
        .compose
        .as_ref()
        .ok_or_else(|| "app is not a compose project".to_string())?;
    let engine = resolve_engine(spec.engine.as_deref())?;
    let file = compose_file(opts, cwd)?;
    let mut args = vec![
        "compose".to_string(),
        "--file".to_string(),
        file.to_string_lossy().to_string(),
    ];
    let project = spec
        .project
        .as_deref()
        .map(str::trim)
        .filter(|project| !project.is_empty())
        .map(str::to_string);
    if let Some(project) = &project {
        args.push("--project-name".to_string());
        args.push(project.clone());
    }
    for profile in &spec.profiles {
        args.push("--profile".to_string());
        args.push(profile.clone());
    }
    args.push("up".to_string());
    args.push("--remove-orphans".to_string());
    args.extend(spec.services.iter().cloned());

    let runtime = ComposeRuntime {
        engine: engine.clone(),
        file,
        cwd: cwd.to_path_buf(),
        project,
        down_args: spec.down_args.clone(),
        services: spec.services.clone(),
    };
    Ok((engine, args, runtime))
}

fn compose_base_args(runtime: &ComposeRuntime) -> Vec<String> {
    let mut args = vec![
        "compose".to_string(),
        "--file".to_string(),
        runtime.file.to_string_lossy().to_string(),
    ];
    if let Some(project) = &runtime.project {
        args.push("--project-name".to_string());
        args.push(project.clone());
    }
    args
}

/// Stop the project and remove its containers (`compose down`).
pub async fn compose_down(runtime: &ComposeRuntime) {
    compose_down_with(runtime, false).await;
}

/// `compose down`, with `--volumes` when the caller wants the data removed.
pub async fn compose_down_with(runtime: &ComposeRuntime, volumes: bool) {
    let mut args = compose_base_args(runtime);
    args.push("down".to_string());
    args.push("--remove-orphans".to_string());
    if volumes {
        args.push("--volumes".to_string());
    }
    args.extend(runtime.down_args.iter().cloned());
    let _ = engine_command(&runtime.engine)
        .args(&args)
        .current_dir(&runtime.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
}

/// Service names of the project, for `fe describe`.
pub async fn compose_services(runtime: &ComposeRuntime) -> Vec<String> {
    let mut args = compose_base_args(runtime);
    args.push("config".to_string());
    args.push("--services".to_string());
    if let Ok(output) = engine_command(&runtime.engine)
        .args(&args)
        .current_dir(&runtime.cwd)
        .stdin(Stdio::null())
        .output()
        .await
    {
        if output.status.success() {
            return String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect();
        }
    }
    Vec::new()
}

/// Summed CPU/memory sample for every container in the project.
pub async fn compose_stats(runtime: &ComposeRuntime) -> Option<(f64, u64)> {
    let mut args = compose_base_args(runtime);
    args.push("ps".to_string());
    args.push("-q".to_string());
    let output = engine_command(&runtime.engine)
        .args(&args)
        .current_dir(&runtime.cwd)
        .stdin(Stdio::null())
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let ids: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect();
    if ids.is_empty() {
        return None;
    }
    let mut args = vec![
        "stats".to_string(),
        "--no-stream".to_string(),
        "--format".to_string(),
        "{{.CPUPerc}}\t{{.MemUsage}}".to_string(),
    ];
    args.extend(ids);
    let output = engine_command(&runtime.engine)
        .args(&args)
        .stdin(Stdio::null())
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_stats_sum(&String::from_utf8_lossy(&output.stdout))
}

/// Parse one line: `12.50%\t1.5MiB / 1GiB`.
pub fn parse_stats(text: &str) -> Option<(f64, u64)> {
    let line = text.lines().find(|line| !line.trim().is_empty())?;
    let mut parts = line.split('\t');
    let cpu = parts
        .next()?
        .trim()
        .trim_end_matches('%')
        .parse::<f64>()
        .ok()?;
    let memory = parts.next()?.trim();
    let used = memory.split('/').next()?.trim();
    Some((cpu, parse_mem(used)?))
}

/// Parse several `stats` lines and sum them.
pub fn parse_stats_sum(text: &str) -> Option<(f64, u64)> {
    let mut cpu = 0.0;
    let mut mem = 0;
    let mut seen = false;
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        if let Some((line_cpu, line_mem)) = parse_stats(line) {
            cpu += line_cpu;
            mem += line_mem;
            seen = true;
        }
    }
    seen.then_some((cpu, mem))
}

fn parse_mem(text: &str) -> Option<u64> {
    let text = text.trim();
    let split = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let value: f64 = number.parse().ok()?;
    let multiplier = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1.0,
        "kb" | "kib" => 1024.0,
        "mb" | "mib" => 1024.0 * 1024.0,
        "gb" | "gib" => 1024.0 * 1024.0 * 1024.0,
        "tb" | "tib" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((value * multiplier) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrite_proto::compose::is_compose_file;
    use ferrite_proto::config::ComposeSpec;

    fn spec(image: &str, name: Option<&str>, depends_on: &[&str]) -> ContainerSpec {
        ContainerSpec {
            image: image.into(),
            name: name.map(str::to_string),
            depends_on: depends_on.iter().map(|d| d.to_string()).collect(),
            ..Default::default()
        }
    }

    fn group() -> StartOptions {
        let mut opts = StartOptions::new("");
        opts.name = Some("immich".into());
        opts.containers = vec![
            spec(
                "ghcr.io/immich-app/immich-server:v1.119.0",
                Some("server"),
                &["valkey"],
            ),
            spec("docker.io/valkey/valkey:9", Some("valkey"), &[]),
            spec(
                "ghcr.io/immich-app/immich-machine-learning:v1.119.0",
                Some("machine-learning"),
                &[],
            ),
        ];
        opts
    }

    #[test]
    fn limits_and_health_flags_reach_the_engine() {
        let mut opts = StartOptions::new("");
        opts.name = Some("cache".into());
        let mut member = spec("redis:7-alpine", Some("cache"), &[]);
        member.healthcheck = Some("redis-cli ping".into());
        member.health_interval = Some("10s".into());
        member.memory = Some("128m".into());
        member.cpus = Some("1.5".into());
        // Empty values must not add a flag.
        member.network = Some("  ".into());
        opts.containers = vec![member];

        let (_engine, args) = run_args(&opts, 1, 0, &BTreeMap::new()).unwrap();
        let line = args.join(" ");
        assert!(line.contains("--health-cmd redis-cli ping"), "{line}");
        assert!(line.contains("--health-interval 10s"), "{line}");
        assert!(line.contains("--memory 128m"), "{line}");
        assert!(line.contains("--cpus 1.5"), "{line}");
        assert!(!line.contains("--network"), "{line}");
    }

    #[test]
    fn members_start_after_their_dependencies() {
        let opts = group();
        let order = order(&opts).unwrap();
        let names = member_names(&opts);
        let position: Vec<&str> = order.iter().map(|i| names[*i].as_str()).collect();
        assert_eq!(position, vec!["valkey", "server", "machine-learning"]);
    }

    #[test]
    fn unknown_dependency_is_rejected() {
        let mut opts = group();
        opts.containers[0].depends_on = vec!["database".into()];
        let err = order(&opts).unwrap_err();
        assert!(err.contains("database"), "{err}");
    }

    #[test]
    fn dependency_cycle_is_rejected() {
        let mut opts = StartOptions::new("");
        opts.containers = vec![
            spec("a:1", Some("a"), &["b"]),
            spec("b:1", Some("b"), &["a"]),
        ];
        let err = order(&opts).unwrap_err();
        assert!(err.contains("cycle"), "{err}");
    }

    #[test]
    fn group_containers_are_named_per_member() {
        let mut opts = group();
        opts.containers[0].name = Some("immich-server".into());
        let names = member_names(&opts);
        assert_eq!(names[1], "valkey");
        assert_eq!(container_name(&opts, 4, 0), "immich-server");
        assert_eq!(container_name(&opts, 4, 1), "valkey");
        // A member without a name falls back to the app name and member name.
        opts.containers[2].name = None;
        assert_eq!(container_name(&opts, 4, 2), "fe-4-immich-machine-learning");
    }

    #[test]
    fn duplicate_member_names_get_a_suffix() {
        let mut opts = StartOptions::new("");
        opts.containers = vec![spec("redis:7", None, &[]), spec("redis:7", None, &[])];
        let names = member_names(&opts);
        assert_eq!(names, vec!["redis", "redis-1"]);
    }

    #[test]
    fn run_args_include_member_labels() {
        let opts = group();
        let (engine, args) = run_args(&opts, 2, 1, &BTreeMap::new()).unwrap();
        assert!(["docker", "podman", "nerdctl"].contains(&engine.as_str()));
        assert!(args.contains(&"ferrite.member=valkey".to_string()));
        assert!(args.contains(&"ferrite.name=immich".to_string()));
        assert_eq!(args.last().unwrap(), "docker.io/valkey/valkey:9");
    }

    #[test]
    fn only_named_volumes_are_removed() {
        assert_eq!(named_volume("immich-data:/data"), Some("immich-data"));
        assert_eq!(named_volume("./data:/data"), None);
        assert_eq!(named_volume("/tmp/data:/data"), None);
        assert_eq!(named_volume("~/data:/data"), None);
        assert_eq!(named_volume("C:\\data:/data"), None);
        assert_eq!(named_volume("sub/dir:/data"), None);
    }

    #[test]
    fn stats_are_summed_over_several_containers() {
        assert_eq!(
            parse_stats_sum("1.5%\t10MiB / 1GiB\n2.5%\t20MiB / 1GiB\n"),
            Some((4.0, 30 * 1024 * 1024))
        );
        assert_eq!(parse_stats("garbage"), None);
    }

    #[test]
    fn compose_file_is_detected_by_name() {
        let dir = std::env::temp_dir().join(format!("ferrite-compose-name-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("docker-compose.yml");
        std::fs::write(&path, "services: {}\n").unwrap();
        assert!(is_compose_file(&path));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn compose_file_is_detected_by_services_key() {
        let dir = std::env::temp_dir().join(format!("ferrite-compose-body-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("stack.yml");
        std::fs::write(&path, "name: demo\nservices:\n  api:\n    image: alpine\n").unwrap();
        assert!(is_compose_file(&path));
        let not = dir.join("ecosystem.config.yaml");
        std::fs::write(&not, "apps:\n  - script: ./a.sh\n").unwrap();
        assert!(!is_compose_file(&not));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn compose_up_args_carry_file_project_and_services() {
        let dir = std::env::temp_dir().join(format!("ferrite-compose-args-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("compose.yaml");
        std::fs::write(&file, "services: {}\n").unwrap();
        let mut opts = StartOptions::new("");
        opts.compose = Some(ComposeSpec {
            file: file.to_string_lossy().to_string(),
            project: Some("immich".into()),
            services: vec!["server".into()],
            profiles: vec!["gpu".into()],
            ..Default::default()
        });
        let (engine, args, runtime) = compose_up_args(&opts, &dir).unwrap();
        assert!(["docker", "podman", "nerdctl"].contains(&engine.as_str()));
        assert!(args.contains(&"--project-name".to_string()));
        assert!(args.contains(&"immich".to_string()));
        assert!(args.contains(&"--profile".to_string()));
        assert!(args.contains(&"up".to_string()));
        assert_eq!(args.last().unwrap(), "server");
        assert_eq!(runtime.project.as_deref(), Some("immich"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn compose_without_a_file_is_rejected() {
        let dir =
            std::env::temp_dir().join(format!("ferrite-compose-missing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut opts = StartOptions::new("");
        opts.compose = Some(ComposeSpec {
            file: "nope.yaml".into(),
            ..Default::default()
        });
        assert!(compose_file(&opts, &dir).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }
}
