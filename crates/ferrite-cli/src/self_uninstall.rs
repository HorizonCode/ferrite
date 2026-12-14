//! `fe uninstall --self`: remove the installed Ferrite binaries.
//!
//! On Windows the binaries are owned by install.ps1, which copies an
//! `uninstall.ps1` next to them. This command only points at that script;
//! deleting files behind the installer's back would leave PATH entries stale.

use anyhow::Result;

use crate::Global;

pub async fn run(purge: bool, global: &Global) -> Result<()> {
    #[cfg(windows)]
    {
        let _ = purge;
        if !global.silent {
            crate::render::hint(&windows_uninstall_hint(), global.color());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        unix::run(purge, global).await
    }
}

#[cfg(windows)]
fn windows_uninstall_hint() -> String {
    windows_uninstall_hint_for(std::env::current_exe().ok().as_deref())
}

/// `exe` is the running `fe.exe`; install.ps1 puts `uninstall.ps1` in
/// `<prefix>`, one directory above the binary. Any prefix works that way, not
/// only the default one.
#[cfg(windows)]
fn windows_uninstall_hint_for(exe: Option<&std::path::Path>) -> String {
    let mut scripts = Vec::new();
    if let Some(prefix) = exe
        .and_then(|exe| exe.parent())
        .and_then(|bin| bin.parent())
    {
        scripts.push(prefix.join("uninstall.ps1"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        scripts.push(
            std::path::PathBuf::from(local)
                .join("Ferrite")
                .join("uninstall.ps1"),
        );
    }
    let program_files = std::env::var_os("ProgramFiles").map(std::path::PathBuf::from);
    for script in scripts {
        if !script.is_file() {
            continue;
        }
        // A prefix under Program Files put the PATH entry in the machine scope,
        // so the uninstaller needs -System to remove it.
        let system = program_files
            .as_deref()
            .is_some_and(|root| script.starts_with(root));
        let suffix = if system { " -System" } else { "" };
        return format!(
            "run powershell -NoProfile -File \"{}\"{suffix} to remove Ferrite",
            script.display()
        );
    }
    "close the running Ferrite processes, then remove the Ferrite folder and its PATH entry"
        .to_string()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn uninstall_hint_points_at_the_prefix_uninstaller() {
        let prefix = std::env::temp_dir().join(format!("ferrite-hint-{}", std::process::id()));
        let bin = prefix.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let script = prefix.join("uninstall.ps1");
        std::fs::write(&script, "").unwrap();

        let hint = windows_uninstall_hint_for(Some(&bin.join("fe.exe")));
        assert!(hint.contains(&script.display().to_string()), "{hint}");
        assert!(!hint.contains("-System"), "{hint}");

        std::fs::remove_dir_all(&prefix).unwrap();
    }

    #[test]
    fn uninstall_hint_is_generic_without_a_script() {
        let missing = std::env::temp_dir().join("ferrite-hint-missing/bin/fe.exe");
        let hint = windows_uninstall_hint_for(Some(&missing));
        assert!(hint.contains("remove the Ferrite folder"), "{hint}");
    }
}

#[cfg(not(windows))]
mod unix {
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use anyhow::{bail, Context, Result};
    use ferrite_api::Client;
    use ferrite_proto::paths::Paths;

    use crate::{render, Global};

    pub(super) async fn run(purge: bool, global: &Global) -> Result<()> {
        let executable = std::env::current_exe().context("cannot locate the running fe binary")?;
        let directory = executable
            .parent()
            .context("cannot locate the Ferrite binary directory")?;
        let paths = Paths::new();

        stop_daemon(&paths).await?;

        let names = ["fe", "fe-daemon", "fe-runtime"];
        let mut removed = Vec::new();
        for name in names {
            let path = directory.join(name);
            if path == executable || !path.is_file() {
                continue;
            }
            std::fs::remove_file(&path).with_context(|| {
                format!(
                    "cannot remove {} (run with sufficient permissions)",
                    path.display()
                )
            })?;
            removed.push(path);
        }

        remove_current(&executable)?;
        removed.push(executable.clone());

        let purged = if purge { remove_home(&paths)? } else { None };

        if !global.silent {
            for path in removed {
                render::done(format!("removed {}", path.display()), global.color());
            }
            if let Some(home) = &purged {
                render::done(format!("removed {}", home.display()), global.color());
            } else if purge {
                render::hint(
                    &format!("Ferrite home did not exist at {}", paths.home().display()),
                    global.color(),
                );
            } else {
                render::hint(
                    &format!(
                        "kept the Ferrite home at {} (use --purge to remove it)",
                        paths.home().display()
                    ),
                    global.color(),
                );
            }
        }
        Ok(())
    }

    async fn stop_daemon(paths: &Paths) -> Result<()> {
        if !ferrite_api::client::daemon_alive(paths).await {
            return Ok(());
        }
        let mut client = Client::connect_existing()
            .await
            .context("cannot connect to the running daemon; run `fe kill` first")?;
        client
            .kill_daemon()
            .await
            .context("cannot stop the running daemon; run `fe kill` first")?;
        let deadline = Instant::now() + Duration::from_secs(10);
        while paths.pid_file().exists() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        if paths.pid_file().exists() {
            bail!("the daemon did not stop; run `fe kill` and retry");
        }
        Ok(())
    }

    fn remove_current(executable: &Path) -> Result<()> {
        std::fs::remove_file(executable).with_context(|| {
            format!(
                "cannot remove {} (run with sufficient permissions)",
                executable.display()
            )
        })
    }

    fn remove_home(paths: &Paths) -> Result<Option<PathBuf>> {
        let home = paths.home();
        if home.as_os_str().is_empty() || home == Path::new("/") || home.components().count() < 2 {
            bail!("refusing to purge unsafe Ferrite home {}", home.display());
        }
        for key in ["HOME", "USERPROFILE"] {
            if let Some(user_home) = std::env::var_os(key) {
                if home.components().eq(Path::new(&user_home).components()) {
                    bail!(
                        "refusing to purge the user home directory {}",
                        home.display()
                    );
                }
            }
        }
        if std::env::current_dir().ok().as_deref() == Some(home) {
            bail!("refusing to purge the current directory");
        }
        if !home.exists() {
            return Ok(None);
        }
        std::fs::remove_dir_all(home)
            .with_context(|| format!("cannot remove {}", home.display()))?;
        Ok(Some(home.to_path_buf()))
    }
}
