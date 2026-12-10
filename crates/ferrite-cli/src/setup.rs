//! First-run setup wizard.
//!
//! Ferrite asks once whether to take over the apps that already run on the
//! machine. The wizard reuses the normal migration commands, so a choice made
//! here is the same as running `fe takeover`, `fe import` or
//! `fe import-containers` by hand.

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::PathBuf;

use anyhow::{bail, Result};
use ferrite_proto::config::GlobalConfig;
use ferrite_proto::lock::FileLock;
use ferrite_proto::paths::Paths;
use ferrite_proto::setup;

use crate::commands::{import_pm2, split_only, startup, takeover, web};
use crate::import_containers;
use crate::render;
use crate::Global;

/// Flags for `fe setup`.
#[derive(Debug, Default)]
pub struct Options {
    pub force: bool,
    pub no_input: bool,
    pub status: bool,
    pub reset: bool,
    pub dry_run: bool,
    pub pm2: bool,
    pub containers: bool,
    pub only: Vec<String>,
    pub undo: bool,
}

/// True when the welcome flow has not run yet and the user did not turn it off.
pub fn should_run() -> bool {
    let paths = Paths::new();
    !setup::is_done(&paths) && GlobalConfig::load(&paths.config_file()).setup_prompt()
}

/// Run the welcome flow or one of the setup subcommands.
pub async fn run(options: Options, global: &Global) -> Result<()> {
    let paths = Paths::new();
    let color = global.color();

    if options.reset {
        setup::reset(&paths)?;
        if !global.silent {
            render::done("setup marker removed; the next command asks again", color);
        }
        return Ok(());
    }
    if options.status {
        print_status(&paths, global);
        return Ok(());
    }
    if options.undo {
        return undo(&paths, global);
    }

    // One setup run at a time, from the CLI or the web UI.
    let Some(_lock) = FileLock::try_acquire(&paths.setup_lock_file())? else {
        bail!("setup is already running in another process");
    };

    // Do not probe PM2 or the container engine when there is nothing to do.
    if !options.force
        && !options.pm2
        && !options.containers
        && !options.dry_run
        && setup::is_done(&paths)
    {
        if !global.silent {
            render::hint(
                "setup is already done; run `fe setup --force` to run it again",
                color,
            );
        }
        return Ok(());
    }
    let status = setup::status(&paths);
    print_found(&status, global);

    if options.dry_run {
        print_dry_run(&status, &options, global);
        return Ok(());
    }

    // Scripted migrations: no questions, no web choice.
    if options.pm2 || options.containers {
        let mut ok = true;
        if options.pm2 {
            ok &= migrate_pm2(&options.only, global).await;
        }
        if options.containers {
            ok &= migrate_containers(&options.only, global).await;
        }
        if ok {
            setup::mark_done(&paths)?;
        }
        if !global.silent {
            render::hint("install the boot entry with `fe startup --install`", color);
        }
        return Ok(());
    }

    let interactive = !options.no_input && io::stdin().is_terminal() && io::stdout().is_terminal();
    if !interactive {
        if !global.silent {
            if status.pm2 {
                render::hint(
                    "migrate PM2 with `fe takeover` (live) or `fe import` (saved dump)",
                    color,
                );
            }
            if status.containers {
                render::hint("import containers with `fe import-containers`", color);
            }
            render::hint("start an app with `fe start <script>`", color);
        }
        setup::mark_done(&paths)?;
        return Ok(());
    }

    // One wizard, two places to finish it. The web UI shows the same choices.
    let web_enabled = GlobalConfig::load(&paths.config_file()).web_enabled();
    if web_enabled {
        let choice = choose(
            "Where do you want to continue setup?",
            &["Here in the CLI", "In the web UI"],
            0,
        )?;
        if choice == 1 {
            // The web UI shows the wizard only while the marker is absent.
            setup::reset(&paths)?;
            match web(global).await {
                Ok(()) if web_listening(&paths) => {
                    if !global.silent {
                        render::hint(
                            "finish setup in the web UI; `fe setup` asks again if you change your mind",
                            color,
                        );
                    }
                    return Ok(());
                }
                Ok(()) => {
                    render::warn("the web UI is not listening; continuing in the CLI", color);
                }
                Err(error) => {
                    render::warn(format!("web UI: {error:#}"), color);
                    render::hint("continuing in the CLI", color);
                }
            }
        }
    }

    if status.pm2 && ask("Migrate your PM2 apps now?", true)? {
        migrate_pm2(&options.only, global).await;
    }

    if status.containers && ask("Import Docker/Podman containers now?", true)? {
        migrate_containers(&options.only, global).await;
    }

    if ask("Install the boot entry now (runs at startup)?", false)? {
        if let Err(error) = startup(None, None, None, None, true, false) {
            render::warn(format!("boot entry: {error:#}"), color);
        }
    }

    if ask("Open the web UI?", true)? {
        if let Err(error) = web(global).await {
            render::warn(format!("web UI: {error:#}"), color);
        }
    }

    setup::mark_done(&paths)?;
    if !global.silent {
        render::done("setup complete", color);
        render::hint(
            "`fe list` shows your apps · `fe setup --force` runs this again",
            color,
        );
    }
    Ok(())
}

async fn migrate_pm2(only: &[String], global: &Global) -> bool {
    let color = global.color();
    let only = split_only(only);
    let result = if setup::pm2_live() {
        takeover(only.clone(), global).await
    } else {
        import_pm2(None, false, false, false, only.clone(), global).await
    };
    match result {
        Ok(()) => true,
        Err(error) => {
            render::warn(format!("PM2 migration failed: {error:#}"), color);
            if setup::pm2_live() {
                // PM2 still owns the apps, so an import would start copies.
                render::hint(
                    "PM2 is still running; stop it with `pm2 kill`, then try `fe import`",
                    color,
                );
                false
            } else {
                render::hint("trying the saved PM2 dump", color);
                match import_pm2(None, false, false, false, only, global).await {
                    Ok(()) => true,
                    Err(error) => {
                        render::warn(format!("PM2 import failed: {error:#}"), color);
                        false
                    }
                }
            }
        }
    }
}

async fn migrate_containers(only: &[String], global: &Global) -> bool {
    match import_containers::run(None, false, false, false, split_only(only), global).await {
        Ok(()) => true,
        Err(error) => {
            render::warn(
                format!("container import failed: {error:#}"),
                global.color(),
            );
            false
        }
    }
}

fn print_found(status: &setup::Status, global: &Global) {
    if global.silent {
        return;
    }
    let color = global.color();
    render::note("Welcome to Ferrite", color);
    println!();
    if status.pm2 {
        println!(
            "  found PM2 apps in {}",
            status.pm2_home.as_deref().unwrap_or("the PM2 home")
        );
    }
    if status.containers {
        println!(
            "  found running containers with {}",
            status.engine.as_deref().unwrap_or("a container engine")
        );
    }
    if !status.pm2 && !status.containers {
        println!("  no PM2 apps or containers found");
    }
    for warning in &status.warnings {
        render::warn(warning.clone(), color);
    }
    println!();
}

fn print_status(paths: &Paths, global: &Global) {
    let status = setup::status(paths);
    println!(
        "setup: {}",
        if status.first_run { "not done" } else { "done" }
    );
    match &status.pm2_home {
        Some(home) => println!("PM2: {home}"),
        None => println!("PM2: not found"),
    }
    match (&status.engine, &status.engine_path) {
        (Some(engine), Some(path)) => println!(
            "{engine}: {path} ({})",
            if status.engine_running {
                "running"
            } else {
                "not running"
            }
        ),
        _ => println!("containers: no engine found"),
    }
    if !global.silent {
        for warning in &status.warnings {
            render::warn(warning.clone(), global.color());
        }
    }
}

fn print_dry_run(status: &setup::Status, options: &Options, global: &Global) {
    if global.silent {
        return;
    }
    let color = global.color();
    let pm2 = options.pm2 || (!options.containers && status.pm2);
    let containers = options.containers || (!options.pm2 && status.containers);
    let mut steps = Vec::new();
    if pm2 {
        steps.push(if setup::pm2_live() {
            "fe takeover"
        } else {
            "fe import"
        });
    }
    if containers {
        steps.push("fe import-containers");
    }
    if steps.is_empty() {
        render::hint("dry run: nothing to migrate", color);
        return;
    }
    for step in steps {
        println!("dry run: would run `{step}`");
    }
    let only = split_only(&options.only);
    if !only.is_empty() {
        println!("  only: {}", only.join(", "));
    }
    render::hint(
        "no apps were changed and the setup marker was not written",
        color,
    );
}

fn undo(paths: &Paths, global: &Global) -> Result<()> {
    setup::reset(paths)?;
    if !global.silent {
        render::done("setup marker removed", global.color());
        let dump = setup::pm2_home().join("dump.pm2");
        if dump.is_file() {
            println!("PM2 dump: {}", dump.display());
        }
        if let Some(backup) = newest_container_backup(paths) {
            println!("container backup: {}", backup.display());
        }
        render::hint(
            "review `fe list`, delete the apps you imported, then `pm2 resurrect` or `fe start <backup>`",
            global.color(),
        );
    }
    Ok(())
}

fn newest_container_backup(paths: &Paths) -> Option<PathBuf> {
    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in std::fs::read_dir(paths.home()).ok()?.flatten() {
        let path = entry.path();
        let name = path.file_name()?.to_string_lossy();
        if !name.starts_with("import-containers-") || !name.ends_with(".json") {
            continue;
        }
        let Ok(modified) = entry.metadata().and_then(|meta| meta.modified()) else {
            continue;
        };
        if newest.as_ref().is_none_or(|(time, _)| modified > *time) {
            newest = Some((modified, path));
        }
    }
    newest.map(|(_, path)| path)
}

/// True when the daemon wrote a web address, so the browser can reach it.
fn web_listening(paths: &Paths) -> bool {
    std::fs::read_to_string(paths.web_url_file())
        .map(|url| !url.trim().is_empty())
        .unwrap_or(false)
}

/// Ask the user to pick one option. An empty answer takes `default`.
fn choose(question: &str, options: &[&str], default: usize) -> Result<usize> {
    println!("  {question}");
    for (index, option) in options.iter().enumerate() {
        println!("    {}. {}", index + 1, option);
    }
    loop {
        print!("  choose [1-{}] ({}) ", options.len(), default + 1);
        io::stdout().flush()?;
        let mut line = String::new();
        if io::stdin().lock().read_line(&mut line)? == 0 {
            return Ok(default);
        }
        let text = line.trim();
        if text.is_empty() {
            return Ok(default);
        }
        if let Ok(number) = text.parse::<usize>() {
            if (1..=options.len()).contains(&number) {
                return Ok(number - 1);
            }
        }
        println!("  please choose a number from 1 to {}", options.len());
    }
}

/// Ask a yes/no question. An empty answer takes `default_yes`.
fn ask(question: &str, default_yes: bool) -> Result<bool> {
    let suffix = if default_yes { "[Y/n]" } else { "[y/N]" };
    loop {
        print!("  {question} {suffix} ");
        io::stdout().flush()?;
        let mut line = String::new();
        if io::stdin().lock().read_line(&mut line)? == 0 {
            return Ok(default_yes);
        }
        match line.trim().to_ascii_lowercase().as_str() {
            "" => return Ok(default_yes),
            "y" | "yes" => return Ok(true),
            "n" | "no" => return Ok(false),
            _ => println!("  please answer y or n"),
        }
    }
}
