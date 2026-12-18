//! `fe` — Ferrite command line interface.

mod color;
mod commands;
mod doctor;
mod import_containers;
mod monit;
mod ports;
mod render;
mod self_uninstall;
mod serve;
mod setup;

use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Result;
use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};

#[derive(Parser, Debug)]
#[command(
    name = "fe",
    version,
    about = "Ferrite — a PM2-compatible process manager",
    arg_required_else_help = true
)]
pub struct Cli {
    /// Disable colored output
    #[arg(long, global = true)]
    pub no_color: bool,
    /// Suppress informational output
    #[arg(short = 's', long, global = true)]
    pub silent: bool,
    /// Run the daemon in the foreground for debugging
    #[arg(long, global = true)]
    pub no_daemon: bool,
    /// Namespace used when starting apps
    #[arg(long, global = true)]
    pub namespace: Option<String>,
    #[command(subcommand)]
    pub command: Cmd,
}

#[derive(Subcommand, Debug)]
pub enum SecretCmd {
    /// Store a secret; without VALUE it is read from stdin
    Set { name: String, value: Option<String> },
    /// List the names of the stored secrets
    #[command(visible_alias = "ls")]
    List,
    /// Remove a secret
    #[command(visible_alias = "rm")]
    Unset { name: String },
}

#[derive(Args, Debug)]
pub struct UpgradeArgs {
    /// Install prefix (default: the prefix of the running fe)
    #[arg(long)]
    pub prefix: Option<PathBuf>,
    /// Git tag or branch to install from (default: the latest release tag)
    #[arg(long = "ref", value_name = "REF")]
    pub git_ref: Option<String>,
    /// Repository to install from
    #[arg(long, value_name = "OWNER/NAME", default_value = "HorizonCode/ferrite")]
    pub repo: String,
    /// Print the version and the source, then stop
    #[arg(long)]
    pub check: bool,
    /// Print the installer command, then stop
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Args, Debug, Default)]
pub struct StartArgs {
    /// Script, ecosystem file, shell command or already-managed target
    #[arg(value_name = "TARGET")]
    pub targets: Vec<String>,
    #[arg(short = 'n', long)]
    pub name: Option<String>,
    #[arg(short = 'i', long)]
    pub instances: Option<String>,
    #[arg(long, alias = "exec_mode")]
    pub exec_mode: Option<String>,
    #[arg(long)]
    pub interpreter: Option<String>,
    #[arg(long, alias = "node_args", alias = "node-args")]
    pub interpreter_args: Option<String>,
    #[arg(long)]
    pub cwd: Option<String>,
    #[arg(long)]
    pub shell: bool,
    #[arg(long)]
    pub watch: bool,
    #[arg(long)]
    pub ignore_watch: Vec<String>,
    #[arg(long)]
    pub watch_delay: Option<u64>,
    /// Watch only these file extensions (repeatable or comma-separated)
    #[arg(long, value_name = "EXT")]
    pub ext: Vec<String>,
    /// Do not pass global variables that contain this text (repeatable)
    #[arg(long = "filter-env", alias = "filter_env", value_name = "TEXT")]
    pub filter_env: Vec<String>,
    #[arg(long, alias = "max_memory_restart")]
    pub max_memory_restart: Option<String>,
    #[arg(long, alias = "max_restarts")]
    pub max_restarts: Option<u32>,
    #[arg(long, alias = "min_uptime")]
    pub min_uptime: Option<String>,
    #[arg(long, alias = "restart_delay")]
    pub restart_delay: Option<u64>,
    #[arg(long)]
    pub exp_backoff_restart_delay: Option<u64>,
    #[arg(
        short = 'c',
        long = "cron-restart",
        visible_alias = "cron",
        alias = "cron_restart"
    )]
    pub cron_restart: Option<String>,
    #[arg(long)]
    pub no_autorestart: bool,
    #[arg(long)]
    pub stop_exit_codes: Vec<i32>,
    #[arg(short = 'k', long = "kill-timeout", alias = "kill_timeout")]
    pub kill_timeout: Option<u64>,
    #[arg(long)]
    pub no_treekill: bool,
    /// Add the app to the list and the dump, but do not start it with `resurrect`
    #[arg(long)]
    pub no_autostart: bool,
    /// Do not collect git version metadata for the app
    #[arg(long)]
    pub no_vizion: bool,
    /// Force source map support on
    #[arg(long)]
    pub source_map_support: bool,
    /// Force source map support off
    #[arg(long)]
    pub disable_source_map_support: bool,
    /// Execute the target as a program without an interpreter (PM2 `-x`)
    #[arg(short = 'x', long = "execute-command", alias = "execute_command")]
    pub execute_command: bool,
    #[arg(long, alias = "wait_ready")]
    pub wait_ready: bool,
    #[arg(long, alias = "listen_timeout")]
    pub listen_timeout: Option<u64>,
    #[arg(long, alias = "shutdown_with_message")]
    pub shutdown_with_message: bool,
    /// Attach to the app's logs and stdin after it starts
    #[arg(long)]
    pub attach: bool,
    /// Check that the app still answers (http://…, tcp:<port>, cmd:<command>)
    #[arg(long, value_name = "SPEC")]
    pub health_check: Option<String>,
    /// Health check interval in milliseconds (default 10000)
    #[arg(long, value_name = "MS")]
    pub health_interval: Option<u64>,
    /// Health check timeout in milliseconds (default 2000)
    #[arg(long, value_name = "MS")]
    pub health_timeout: Option<u64>,
    /// Failed checks before an app counts as unhealthy (default 3)
    #[arg(long, value_name = "N")]
    pub health_retries: Option<u32>,
    /// Keep an unhealthy app running instead of restarting it
    #[arg(long)]
    pub no_health_restart: bool,
    /// Inject this secret into the app environment (repeatable; `all` takes every secret)
    #[arg(long = "secret", value_name = "NAME")]
    pub secret: Vec<String>,
    /// Run a shell task in the app directory before each start (repeatable)
    #[arg(long = "pre-start-task", alias = "pre-start", value_name = "COMMAND")]
    pub pre_start_task: Vec<String>,
    /// Run a shell task in the app directory after each start (repeatable)
    #[arg(long = "post-task", alias = "post-start-task", value_name = "COMMAND")]
    pub post_task: Vec<String>,
    #[arg(short = 'o', long, alias = "output", alias = "out_file")]
    pub out_file: Option<String>,
    #[arg(short = 'e', long, alias = "error", alias = "error_file")]
    pub error_file: Option<String>,
    #[arg(short = 'l', long, alias = "log", alias = "log_file")]
    pub log_file: Option<String>,
    #[arg(long, alias = "merge_logs")]
    pub merge_logs: bool,
    #[arg(long, alias = "log_date_format")]
    pub log_date_format: Option<String>,
    #[arg(long)]
    pub time: bool,
    /// Log output style: `raw` or `json`
    #[arg(long = "log-type", alias = "log_type")]
    pub log_type: Option<String>,
    /// Write no log files; the live stream still works
    #[arg(long)]
    pub disable_logs: bool,
    /// PID file path
    #[arg(short = 'p', long = "pid", alias = "pid_file", value_name = "PATH")]
    pub pid_file: Option<String>,
    /// Select an `env_<name>` block from an ecosystem file
    #[arg(long)]
    pub env: Option<String>,
    /// Only start the named apps from an ecosystem file
    #[arg(long)]
    pub only: Option<String>,
    #[arg(long)]
    pub force: bool,
    #[arg(long)]
    pub user: Option<String>,
    #[arg(long)]
    pub uid: Option<String>,
    #[arg(long)]
    pub gid: Option<String>,
    #[arg(long)]
    pub no_automation: bool,
    /// Print the started records as JSON
    #[arg(long)]
    pub json: bool,
    /// Run a container image instead of a script (docker/podman/nerdctl)
    #[arg(long, value_name = "IMAGE")]
    pub image: Option<String>,
    /// Container engine binary; auto-detected when omitted
    #[arg(long, value_name = "ENGINE")]
    pub engine: Option<String>,
    /// Publish a container port (repeatable)
    #[arg(long = "port", value_name = "HOST:CONTAINER")]
    pub container_port: Vec<String>,
    /// Mount a container volume (repeatable)
    #[arg(long = "volume", value_name = "SRC:DST")]
    pub container_volume: Vec<String>,
    /// Container network
    #[arg(long)]
    pub network: Option<String>,
    /// Image pull policy: always, missing or never
    #[arg(long)]
    pub pull: Option<String>,
    /// Container name; defaults to `fe-<id>-<app>`
    #[arg(long = "container-name")]
    pub container_name: Option<String>,
    /// Working directory inside the container
    #[arg(long = "container-workdir")]
    pub container_workdir: Option<String>,
    /// Health command the engine runs inside the container
    #[arg(long = "container-healthcheck", value_name = "COMMAND")]
    pub container_healthcheck: Option<String>,
    /// Container health check interval (`30s`, `1m`)
    #[arg(long = "container-health-interval", value_name = "INTERVAL")]
    pub container_health_interval: Option<String>,
    /// Container memory limit (`512m`, `1g`)
    #[arg(long = "container-memory", value_name = "LIMIT")]
    pub container_memory: Option<String>,
    /// Container CPU limit (`1.5`)
    #[arg(long = "container-cpus", value_name = "CPUS")]
    pub container_cpus: Option<String>,
    /// Arguments passed to the app (after `--`)
    #[arg(last = true)]
    pub args: Vec<String>,
}

#[derive(Subcommand, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum Cmd {
    /// Start an app, ecosystem file or shell command
    Start(StartArgs),
    /// Stop a process (keeps it in the list)
    Stop {
        #[arg(value_name = "TARGET", required = true)]
        targets: Vec<String>,
    },
    /// Restart a process
    Restart {
        #[arg(value_name = "TARGET", required = true)]
        targets: Vec<String>,
        /// Refresh the environment from this shell
        #[arg(long = "reload-env", alias = "update-env")]
        reload_env: bool,
    },
    /// Zero-downtime reload (cluster apps), restart otherwise
    Reload {
        #[arg(value_name = "TARGET", required = true)]
        targets: Vec<String>,
        /// Refresh the environment from this shell
        #[arg(long = "reload-env", alias = "update-env")]
        reload_env: bool,
    },
    /// Reload using the app's shutdown message protocol
    #[command(name = "gracefulReload", visible_alias = "graceful-reload")]
    GracefulReload {
        #[arg(value_name = "TARGET", required = true)]
        targets: Vec<String>,
        /// Refresh the environment from this shell
        #[arg(long = "reload-env", alias = "update-env")]
        reload_env: bool,
    },
    /// Stop a process and remove it from the list
    #[command(visible_alias = "del")]
    Delete {
        #[arg(value_name = "TARGET", required = true)]
        targets: Vec<String>,
        /// Also remove the app's containers from the engine
        #[arg(long)]
        containers: bool,
        /// Also remove the app's volumes (implies --containers)
        #[arg(short = 'v', long)]
        volumes: bool,
    },
    /// Scale a cluster-mode app
    Scale { name: String, n: String },
    /// Reset restart counters
    Reset {
        #[arg(value_name = "TARGET", required = true)]
        targets: Vec<String>,
    },
    /// Stop everything and shut the daemon down
    Kill,
    /// List managed processes
    #[command(visible_aliases = ["ls", "l", "status", "ps"])]
    List {
        #[arg(long)]
        modules: bool,
        #[arg(long)]
        json: bool,
    },
    /// Raw JSON process list
    Jlist,
    /// Pretty JSON process list
    Prettylist,
    /// Show every detail of a process
    #[command(visible_aliases = ["show", "desc", "info"])]
    Describe {
        #[arg(value_name = "TARGET", required = true)]
        targets: Vec<String>,
    },
    /// Interactive dashboard (CPU/memory sparklines + logs)
    #[command(visible_aliases = ["imonit", "dashboard", "dash"])]
    Monit {
        /// Log lines kept per app in the log pane
        #[arg(long, value_name = "N", default_value_t = 200)]
        lines: usize,
    },
    /// Print pids
    Pid { name: Option<String> },
    /// Print ids for a name
    Id { name: String },
    /// Check whether the daemon is alive
    Ping,
    /// Print a diagnostic bundle
    Report,
    /// Check the local Ferrite setup
    Doctor,
    /// Show the ports of every app
    Ports,
    /// Store and remove secrets outside the ecosystem file
    #[command(subcommand)]
    Secret(SecretCmd),
    /// Stream logs, or search the log files
    #[command(visible_alias = "log")]
    Logs {
        #[arg(value_name = "TARGET")]
        targets: Vec<String>,
        /// Only lines that contain this text (case-insensitive)
        #[arg(long, value_name = "TEXT")]
        grep: Option<String>,
        /// Print only the last N lines of each file
        #[arg(long, value_name = "N")]
        lines: Option<usize>,
        /// Read the error log files only
        #[arg(long, alias = "err")]
        errors: bool,
        /// Read the stdout log files only
        #[arg(long)]
        out: bool,
        /// Print lines without the id and name prefix
        #[arg(long)]
        raw: bool,
        /// Print one JSON object per line
        #[arg(long)]
        json: bool,
        /// Prefix every line with a timestamp
        #[arg(long)]
        timestamp: bool,
    },
    /// Truncate log files
    #[command(visible_alias = "flushLogs")]
    Flush {
        #[arg(value_name = "TARGET")]
        targets: Vec<String>,
    },
    /// Reopen log files (for external logrotate)
    #[command(name = "reloadLogs", visible_alias = "reload-logs")]
    ReloadLogs,
    /// Install a module or a built-in module
    #[command(visible_alias = "module:install")]
    Install {
        spec: Vec<String>,
        #[arg(long)]
        name: Option<String>,
    },
    /// Update an npm module to the latest version and restart it
    #[command(name = "module:update", visible_alias = "module-update")]
    ModuleUpdate { name: String },
    /// Uninstall a module, or the Ferrite binaries with --self
    #[command(visible_alias = "module:uninstall")]
    Uninstall {
        #[arg(value_name = "MODULE")]
        name: Option<String>,
        /// Remove the Ferrite binaries in this executable's directory
        #[arg(long = "self", conflicts_with = "name")]
        self_uninstall: bool,
        /// Also remove the Ferrite home directory (requires --self)
        #[arg(long)]
        purge: bool,
    },
    /// Update fe from the repository
    Upgrade(UpgradeArgs),
    /// Scaffold a new module
    #[command(name = "module:generate", visible_alias = "module-generate")]
    ModuleGenerate { name: String },
    /// List or change the modules of one app
    Module {
        /// App name or id
        #[arg(value_name = "APP")]
        target: String,
        #[command(subcommand)]
        action: Option<ModuleCommand>,
    },
    /// Publish a module with npm
    #[command(visible_alias = "module:publish")]
    Publish,
    /// Package a module with npm pack
    Package,
    /// Persist the current process list
    #[command(visible_alias = "dump")]
    Save {
        /// Overwrite the dump even when the process list is empty
        #[arg(long)]
        force: bool,
    },
    /// Empty the saved process list dump file
    Cleardump,
    /// Install the default log rotation settings (built in)
    Logrotate,
    /// Restore processes from the dump file
    Resurrect {
        #[arg(long)]
        force: bool,
    },
    /// Import every process saved by `pm2 save`
    #[command(name = "import", visible_alias = "import-pm2")]
    Import {
        /// PM2 home directory or dump file (default: $PM2_HOME or ~/.pm2)
        #[arg(value_name = "PATH")]
        path: Option<PathBuf>,
        /// Replace processes that are already managed
        #[arg(long)]
        force: bool,
        /// Do not copy historical log files from the PM2 directory
        #[arg(long)]
        no_logs: bool,
        /// Parse the dump and report what would happen without starting anything
        #[arg(long)]
        dry_run: bool,
        /// Only import these app names (repeatable or comma-separated)
        #[arg(long, value_name = "NAME")]
        only: Vec<String>,
    },
    /// Take over a running PM2: import its apps, remove its autostart, start them here
    Takeover {
        /// Only take over these app names (repeatable or comma-separated)
        #[arg(long, value_name = "NAME")]
        only: Vec<String>,
    },
    /// Set up Ferrite and offer to migrate existing apps
    Setup {
        /// Ask again even if setup was already done
        #[arg(long)]
        force: bool,
        /// Print the migration commands instead of asking questions
        #[arg(long)]
        no_input: bool,
        /// Print the setup marker and what was detected
        #[arg(long)]
        status: bool,
        /// Remove the setup marker so the next command asks again
        #[arg(long)]
        reset: bool,
        /// Print the migration commands without running them
        #[arg(long)]
        dry_run: bool,
        /// Migrate PM2 only, without questions
        #[arg(long)]
        pm2: bool,
        /// Import containers only, without questions
        #[arg(long)]
        containers: bool,
        /// Only migrate these app names (repeatable or comma-separated)
        #[arg(long, value_name = "NAME")]
        only: Vec<String>,
        /// Remove the marker and print rollback information
        #[arg(long)]
        undo: bool,
    },
    /// Import existing Docker/Podman containers and Compose projects
    #[command(
        name = "import-containers",
        visible_aliases = ["import-docker", "import-podman"]
    )]
    ImportContainers {
        /// Container engine binary; detected when omitted
        #[arg(long, value_name = "ENGINE")]
        engine: Option<String>,
        /// Also import containers that are not running
        #[arg(long)]
        all: bool,
        /// Replace apps that Ferrite already manages
        #[arg(long)]
        force: bool,
        /// Show what would be imported without removing or starting anything
        #[arg(long)]
        dry_run: bool,
        /// Only import these app names (repeatable or comma-separated)
        #[arg(long, value_name = "NAME")]
        only: Vec<String>,
    },
    /// Generate and install an init service
    Startup {
        system: Option<String>,
        #[arg(short = 'u', long)]
        user: Option<String>,
        #[arg(long = "hp")]
        home: Option<String>,
        #[arg(long)]
        service_name: Option<String>,
        /// Only print the service file and the commands; change nothing
        #[arg(long)]
        print: bool,
        /// The service is installed by default; kept for older scripts
        #[arg(long, hide = true)]
        install: bool,
        /// Windows: start at boot as LocalSystem instead of at logon
        #[arg(long)]
        boot: bool,
    },
    /// Remove the generated init service
    Unstartup {
        system: Option<String>,
        #[arg(long)]
        service_name: Option<String>,
        #[arg(long)]
        install: bool,
    },
    /// Send a signal to a process
    #[command(name = "sendSignal", visible_alias = "send-signal")]
    SendSignal {
        signal: String,
        #[arg(value_name = "TARGET", required = true)]
        targets: Vec<String>,
    },
    /// Write a line to the app's stdin
    Send {
        target: String,
        #[arg(value_name = "MESSAGE", required = true)]
        message: Vec<String>,
    },
    /// Start or restart apps from an ecosystem file
    #[command(name = "startOrRestart", visible_alias = "start-or-restart")]
    StartOrRestart {
        #[arg(value_name = "TARGET", required = true)]
        targets: Vec<String>,
        /// Refresh the environment from this shell
        #[arg(long = "reload-env", alias = "update-env")]
        reload_env: bool,
    },
    /// Start or zero-downtime reload apps from an ecosystem file
    #[command(name = "startOrReload", visible_alias = "start-or-reload")]
    StartOrReload {
        #[arg(value_name = "TARGET", required = true)]
        targets: Vec<String>,
        /// Refresh the environment from this shell
        #[arg(long = "reload-env", alias = "update-env")]
        reload_env: bool,
    },
    /// Start or gracefully reload apps from an ecosystem file
    #[command(
        name = "startOrGracefulReload",
        visible_alias = "start-or-graceful-reload"
    )]
    StartOrGracefulReload {
        #[arg(value_name = "TARGET", required = true)]
        targets: Vec<String>,
        /// Refresh the environment from this shell
        #[arg(long = "reload-env", alias = "update-env")]
        reload_env: bool,
    },
    /// Invoke a custom action exposed by a Node app
    Trigger {
        target: String,
        action: String,
        #[arg(last = true)]
        params: Vec<String>,
    },
    /// Attach this terminal to a process (Ctrl-C detaches)
    Attach { target: String },
    /// Set a global config key; with no arguments, list the keys
    Set {
        key: Option<String>,
        value: Option<String>,
    },
    /// Read a global config key; with no key, print the whole config
    Get { key: Option<String> },
    /// Print the whole config
    Conf { key: Option<String> },
    /// Read a config key, or set it when a value is given
    Config {
        key: Option<String>,
        value: Option<String>,
    },
    /// Remove a global config key
    Unset { key: String },
    /// Set several keys at once (`k1 v1 k2 v2` or `k1=v1`)
    Multiset {
        #[arg(value_name = "PAIR", required = true)]
        pairs: Vec<String>,
    },
    /// Print a process environment
    Env {
        #[arg(value_name = "TARGET", required = true)]
        targets: Vec<String>,
    },
    /// Restart the daemon preserving the process list
    #[command(visible_alias = "updatePM2")]
    Update,
    /// Generate a sample ecosystem file
    #[command(visible_alias = "init")]
    Ecosystem {
        #[arg(long)]
        format: Option<String>,
        #[arg(long)]
        force: bool,
    },
    /// Show the daemon's web UI address and access token
    Web,
    /// Replace the web token and sign out every dashboard session
    #[command(name = "web:rotate", visible_alias = "web-rotate")]
    WebRotate,
    /// Serve a directory as a managed process
    #[command(visible_alias = "expose")]
    Serve {
        path: Option<String>,
        port: Option<u16>,
        #[arg(long)]
        spa: bool,
        #[arg(long)]
        name: Option<String>,
        #[arg(long = "basic-auth-username")]
        basic_auth_username: Option<String>,
        #[arg(long = "basic-auth-password")]
        basic_auth_password: Option<String>,
    },
    /// Static file server used by `fe serve`
    #[command(name = "__serve", hide = true)]
    InternalServe {
        root: String,
        #[arg(long)]
        port: u16,
        #[arg(long)]
        spa: bool,
        #[arg(long)]
        user: Option<String>,
        #[arg(long)]
        pass: Option<String>,
    },
    /// Deploy with SSH + git
    Deploy {
        file: Option<String>,
        env_name: Option<String>,
        #[arg(value_name = "COMMAND")]
        args: Vec<String>,
        #[arg(long)]
        force: bool,
    },
    /// Print shell completions
    Completion { shell: Option<String> },
}

#[derive(Subcommand, Debug)]
pub enum ModuleCommand {
    /// Add a module to an app, or change the module with the same name
    Add {
        name: String,
        script: String,
        /// Extra environment key for this module, as KEY=VALUE (repeatable)
        #[arg(long = "env", value_name = "KEY=VALUE")]
        env: Vec<String>,
        /// Argument for the module script (repeatable)
        #[arg(long = "arg", value_name = "ARG", allow_hyphen_values = true)]
        arg: Vec<String>,
        /// Add the module switched off
        #[arg(long)]
        disabled: bool,
    },
    /// Switch a module on
    Enable { name: String },
    /// Switch a module off and stop it
    Disable { name: String },
    /// Remove a module from the app
    #[command(visible_alias = "rm")]
    Remove { name: String },
}

pub struct Global {
    pub no_color: bool,
    pub silent: bool,
    pub no_daemon: bool,
    pub namespace: Option<String>,
}

impl Global {
    pub fn color(&self) -> bool {
        !self.no_color && std::env::var_os("NO_COLOR").is_none() && std::io::stdout().is_terminal()
    }
}

/// A closed stdout (`fe list | head`) must end the process quietly instead of
/// panicking inside `println!`.
fn quiet_broken_pipe() {
    #[cfg(unix)]
    unsafe {
        // Rust ignores SIGPIPE at startup; restore the default so the kernel
        // ends the process when the reader goes away.
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    #[cfg(windows)]
    {
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if info.to_string().contains("failed printing to stdout") {
                std::process::exit(0);
            }
            default_hook(info);
        }));
    }
}

/// Clap output gets the dashboard palette too: `fe help`, `fe --help` and
/// usage errors must look like the rest of the CLI. Without color, clap must
/// not emit codes of its own either.
/// Clap prints `--version` as plain text. Catch it before parsing so the
/// version line can use the dashboard palette. Only top-level flags count:
/// `fe start --version` must stay a usage error.
fn version_requested() -> bool {
    let mut takes_value = false;
    for arg in std::env::args().skip(1) {
        if takes_value {
            takes_value = false;
            continue;
        }
        match arg.as_str() {
            "--version" | "-V" => return true,
            "--no-color" | "-s" | "--silent" | "--no-daemon" => {}
            "--namespace" => takes_value = true,
            flag if flag.starts_with("--namespace=") => {}
            _ => return false,
        }
    }
    false
}

/// Clap wraps the about text by its raw length, so color codes would break the
/// banner. A template writes the banner as fixed text instead.
fn help_template(color: bool) -> String {
    format!(
        "{{before-help}}{}\n\n{{usage-heading}} {{usage}}\n\n{{all-args}}{{after-help}}",
        render::about(color)
    )
}

fn styled_command(color: bool) -> clap::Command {
    let command = Cli::command()
        .about(render::about(color))
        .help_template(help_template(color));
    if color {
        command.styles(render::clap_styles())
    } else {
        command.color(clap::ColorChoice::Never)
    }
}

#[cfg(not(windows))]
#[tokio::main(flavor = "multi_thread")]
async fn main() -> ExitCode {
    run().await
}

/// The Windows main thread stack is 1 MB. Clap builds the command tree, which
/// needs more room as the subcommand list grows, so run on a larger stack.
#[cfg(windows)]
fn main() -> ExitCode {
    let worker = std::thread::Builder::new()
        .name("fe".to_string())
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    eprintln!("fe: cannot start the runtime: {error}");
                    return ExitCode::FAILURE;
                }
            };
            runtime.block_on(run())
        });
    match worker {
        Ok(handle) => handle.join().unwrap_or(ExitCode::FAILURE),
        Err(error) => {
            eprintln!("fe: cannot start: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> ExitCode {
    quiet_broken_pipe();
    // `--no-color` must be known before clap prints help or a usage error.
    // Arguments after `--` go to the app, so they must not turn color off.
    let no_color = std::env::args()
        .skip(1)
        .take_while(|arg| arg != "--")
        .any(|arg| arg == "--no-color");
    let wants_color =
        !no_color && std::env::var_os("NO_COLOR").is_none() && std::io::stdout().is_terminal();
    if version_requested() {
        render::version(wants_color);
        return ExitCode::SUCCESS;
    }
    let matches = styled_command(wants_color).get_matches();
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|error| error.exit());
    let error_color =
        !cli.no_color && std::env::var_os("NO_COLOR").is_none() && std::io::stderr().is_terminal();
    let global = Global {
        no_color: cli.no_color,
        silent: cli.silent,
        no_daemon: cli.no_daemon,
        namespace: cli.namespace,
    };
    // The first interactive command asks once where to finish setup. Scripts
    // and pipes never see the questions, and `fe setup` is always available.
    if first_run_setup(&cli.command)
        && !cli.silent
        && std::io::stdin().is_terminal()
        && std::io::stdout().is_terminal()
        && setup::should_run()
    {
        if let Err(error) = setup::run(setup::Options::default(), &global).await {
            render::warn(format!("setup: {error:#}"), global.color());
        }
    }
    match dispatch(cli.command, &global).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            render::fail(format!("{error:#}"), error_color);
            ExitCode::FAILURE
        }
    }
}

/// Commands that must not start the welcome flow: setup itself, the migration
/// commands a user already chose, and commands that do not manage apps.
fn first_run_setup(command: &Cmd) -> bool {
    !matches!(
        command,
        Cmd::Setup { .. }
            | Cmd::Completion { .. }
            | Cmd::Import { .. }
            | Cmd::Takeover { .. }
            | Cmd::ImportContainers { .. }
            | Cmd::Startup { .. }
            | Cmd::Unstartup { .. }
            | Cmd::Uninstall { .. }
            | Cmd::InternalServe { .. }
            | Cmd::Web
            | Cmd::WebRotate
            | Cmd::Deploy { .. }
            | Cmd::Ecosystem { .. }
            | Cmd::ModuleGenerate { .. }
            | Cmd::Module { .. }
            | Cmd::Publish
            | Cmd::Package
            | Cmd::Upgrade(_)
            | Cmd::Kill
            | Cmd::Ping
            | Cmd::Report
            | Cmd::Doctor
            | Cmd::Config { .. }
            | Cmd::Cleardump
            | Cmd::Logrotate
            | Cmd::Secret { .. }
    )
}

async fn dispatch(command: Cmd, global: &Global) -> Result<()> {
    use commands as c;
    match command {
        Cmd::Start(args) => c::start(args, global).await,
        Cmd::Stop { targets } => c::stop(targets, global).await,
        Cmd::Restart {
            targets,
            reload_env,
        } => c::restart(targets, reload_env, global).await,
        Cmd::Reload {
            targets,
            reload_env,
        } => c::reload(targets, false, reload_env, global).await,
        Cmd::GracefulReload {
            targets,
            reload_env,
        } => c::reload(targets, true, reload_env, global).await,
        Cmd::Delete {
            targets,
            containers,
            volumes,
        } => c::delete(targets, containers, volumes, global).await,
        Cmd::Scale { name, n } => c::scale(name, n, global).await,
        Cmd::Reset { targets } => c::reset(targets, global).await,
        Cmd::Kill => c::kill(global).await,
        Cmd::List { modules, json } => c::list(modules, json, global).await,
        Cmd::Jlist => c::jlist(false, global).await,
        Cmd::Prettylist => c::jlist(true, global).await,
        Cmd::Describe { targets } => c::describe(targets, global).await,
        Cmd::Monit { lines } => monit::run(global, lines).await,
        Cmd::Pid { name } => c::pid(name, global).await,
        Cmd::Id { name } => c::id(name, global).await,
        Cmd::Ping => c::ping(global).await,
        Cmd::Report => c::report(global).await,
        Cmd::Logs {
            targets,
            grep,
            lines,
            errors,
            out,
            raw,
            json,
            timestamp,
        } => {
            let filter = ferrite_proto::logsearch::LogFilter {
                grep,
                lines,
                errors,
            };
            c::logs(
                targets,
                filter,
                c::LogOpts {
                    errors,
                    out,
                    raw,
                    json,
                    timestamp,
                },
                global,
            )
            .await
        }
        Cmd::Flush { targets } => c::flush(targets, global).await,
        Cmd::ReloadLogs => c::reload_logs(global).await,
        Cmd::Install { spec, name } => c::install(spec, name, global).await,
        Cmd::ModuleUpdate { name } => c::module_update(name, global).await,
        Cmd::Uninstall {
            name,
            self_uninstall,
            purge,
        } => c::uninstall(name, self_uninstall, purge, global).await,
        Cmd::ModuleGenerate { name } => c::module_generate(name, global.color()),
        Cmd::Module { target, action } => c::module(target, action, global).await,
        Cmd::Upgrade(args) => c::upgrade(args, global),
        Cmd::Publish => c::npm_command("publish"),
        Cmd::Package => c::npm_command("pack"),
        Cmd::Save { force } => c::save(force, global).await,
        Cmd::Cleardump => c::cleardump(global),
        Cmd::Logrotate => c::install(vec!["ferrite-logrotate".into()], None, global).await,
        Cmd::StartOrRestart {
            targets,
            reload_env,
        } => c::restart(targets, reload_env, global).await,
        Cmd::StartOrReload {
            targets,
            reload_env,
        } => c::start_or_reload(targets, false, reload_env, global).await,
        Cmd::StartOrGracefulReload {
            targets,
            reload_env,
        } => c::start_or_reload(targets, true, reload_env, global).await,
        Cmd::Resurrect { force } => c::resurrect(force, global).await,
        Cmd::Import {
            path,
            force,
            no_logs,
            dry_run,
            only,
        } => c::import_pm2(path, force, no_logs, dry_run, only, global).await,
        Cmd::Takeover { only } => c::takeover(only, global).await,
        Cmd::Setup {
            force,
            no_input,
            status,
            reset,
            dry_run,
            pm2,
            containers,
            only,
            undo,
        } => {
            setup::run(
                setup::Options {
                    force,
                    no_input,
                    status,
                    reset,
                    dry_run,
                    pm2,
                    containers,
                    only,
                    undo,
                },
                global,
            )
            .await
        }
        Cmd::ImportContainers {
            engine,
            all,
            force,
            dry_run,
            only,
        } => import_containers::run(engine, all, force, dry_run, only, global).await,
        Cmd::Startup {
            system,
            user,
            home,
            service_name,
            install: _,
            print,
            boot,
        } => c::startup(system, user, home, service_name, print, boot),
        Cmd::Unstartup {
            system,
            service_name,
            install,
        } => c::unstartup(system, service_name, install),
        Cmd::SendSignal { signal, targets } => c::send_signal(signal, targets, global).await,
        Cmd::Send { target, message } => c::send(target, message.join(" "), global).await,
        Cmd::Trigger {
            target,
            action,
            params,
        } => c::trigger(target, action, params, global).await,
        Cmd::Attach { target } => c::attach(target, global).await,
        Cmd::Set { key, value } => c::set(key, value, global).await,
        Cmd::Get { key } => c::get(key),
        Cmd::Config { key, value } => c::config(key, value, global).await,
        Cmd::Conf { key } => c::conf(key),
        Cmd::Unset { key } => c::unset(key, global).await,
        Cmd::Multiset { pairs } => c::multiset(pairs, global).await,
        Cmd::Env { targets } => c::env(targets, global).await,
        Cmd::Update => c::update(global).await,
        Cmd::Ecosystem { format, force } => c::ecosystem(format, force, global),
        Cmd::Web => c::web(global).await,
        Cmd::WebRotate => c::web_rotate(global).await,
        Cmd::Serve {
            path,
            port,
            spa,
            name,
            basic_auth_username,
            basic_auth_password,
        } => {
            c::serve(
                path,
                port,
                spa,
                name,
                basic_auth_username,
                basic_auth_password,
                global,
            )
            .await
        }
        Cmd::InternalServe {
            root,
            port,
            spa,
            user,
            pass,
        } => serve::run(root, port, spa, user.zip(pass), global).await,
        Cmd::Deploy {
            file,
            env_name,
            args,
            force,
        } => c::deploy(file, env_name, args, force),
        Cmd::Doctor => doctor::run(global).await,
        Cmd::Ports => ports::run(global).await,
        Cmd::Secret(command) => match command {
            SecretCmd::Set { name, value } => c::secret_set(name, value, global),
            SecretCmd::List => c::secret_list(global),
            SecretCmd::Unset { name } => c::secret_unset(name, global),
        },
        Cmd::Completion { shell } => completion(shell),
    }
}

fn completion(shell: Option<String>) -> Result<()> {
    use clap_complete::generate;
    use clap_complete::shells::{Bash, Fish, Zsh};
    let shell = shell.unwrap_or_else(|| "bash".to_string());
    let mut cmd = Cli::command();
    let mut out = std::io::stdout();
    match shell.to_ascii_lowercase().as_str() {
        "bash" => generate(Bash, &mut cmd, "fe", &mut out),
        "zsh" => generate(Zsh, &mut cmd, "fe", &mut out),
        "fish" => generate(Fish, &mut cmd, "fe", &mut out),
        other => anyhow::bail!("unsupported shell `{other}` (choose bash, zsh or fish)"),
    }
    Ok(())
}
