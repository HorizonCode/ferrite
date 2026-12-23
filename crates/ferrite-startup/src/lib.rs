//! Init-system unit generation (`fe startup` / `fe unstartup`).

use std::path::PathBuf;
use std::str::FromStr;

use anyhow::{Result, anyhow};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum InitSystem {
    Systemd,
    Upstart,
    Launchd,
    OpenRc,
    Rcd,
    SystemV,
    Windows,
}

impl InitSystem {
    pub fn as_str(&self) -> &'static str {
        match self {
            InitSystem::Systemd => "systemd",
            InitSystem::Upstart => "upstart",
            InitSystem::Launchd => "launchd",
            InitSystem::OpenRc => "openrc",
            InitSystem::Rcd => "rcd",
            InitSystem::SystemV => "systemv",
            InitSystem::Windows => "windows",
        }
    }
}

impl std::fmt::Display for InitSystem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for InitSystem {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        match s.to_ascii_lowercase().as_str() {
            "systemd" => Ok(InitSystem::Systemd),
            "upstart" => Ok(InitSystem::Upstart),
            "launchd" | "darwin" => Ok(InitSystem::Launchd),
            "openrc" => Ok(InitSystem::OpenRc),
            "rcd" | "freebsd" => Ok(InitSystem::Rcd),
            "systemv" | "sysv" => Ok(InitSystem::SystemV),
            "windows" => Ok(InitSystem::Windows),
            other => Err(anyhow!(
                "unknown init system `{other}` (expected systemd, upstart, launchd, openrc, rcd, systemv or windows)"
            )),
        }
    }
}

#[cfg(target_os = "macos")]
pub fn detect() -> InitSystem {
    InitSystem::Launchd
}

#[cfg(target_os = "freebsd")]
pub fn detect() -> InitSystem {
    InitSystem::Rcd
}

#[cfg(target_os = "windows")]
pub fn detect() -> InitSystem {
    InitSystem::Windows
}

#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "freebsd", target_os = "windows"))
))]
pub fn detect() -> InitSystem {
    if std::path::Path::new("/run/systemd/system").exists() {
        InitSystem::Systemd
    } else if std::path::Path::new("/sbin/initctl").exists() {
        InitSystem::Upstart
    } else if std::path::Path::new("/sbin/openrc-run").exists() {
        InitSystem::OpenRc
    } else {
        InitSystem::SystemV
    }
}

#[cfg(not(any(unix, target_os = "windows")))]
pub fn detect() -> InitSystem {
    InitSystem::SystemV
}

#[derive(Clone, Debug)]
pub struct StartupOptions {
    pub system: InitSystem,
    pub user: String,
    pub home: PathBuf,
    pub service_name: String,
    pub bin_dir: PathBuf,
    /// Windows: start at boot as LocalSystem instead of at user logon.
    pub boot: bool,
}

impl StartupOptions {
    pub fn new(system: InitSystem) -> Self {
        let user = std::env::var("USER")
            .or_else(|_| std::env::var("USERNAME"))
            .unwrap_or_else(|_| "root".to_string());
        let bin_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("/usr/local/bin"));
        StartupOptions {
            system,
            user,
            home: ferrite_proto_paths_home(),
            service_name: "ferrite".to_string(),
            bin_dir,
            boot: false,
        }
    }

    /// Who runs the boot entry, and what rights it takes to create it.
    pub fn privilege_note(&self) -> String {
        if self.system != InitSystem::Windows {
            return String::new();
        }
        if self.boot {
            "A boot task runs as LocalSystem (S-1-5-18) before anyone logs \
             on, so it needs no stored password. Creating it needs an \
             administrator prompt, and the apps see the SYSTEM environment \
             (for example USERPROFILE points into the system profile)."
                .to_string()
        } else {
            format!(
                "A logon task runs as {user} with an interactive token and no \
                 stored password. Creating it needs an elevated prompt \
                 (schtasks refuses without one). It starts only after {user} \
                 logs on.",
                user = self.user
            )
        }
    }

    fn daemon(&self) -> String {
        let name = if self.system == InitSystem::Windows {
            "fe-daemon.exe"
        } else {
            "fe-daemon"
        };
        self.bin_dir.join(name).to_string_lossy().to_string()
    }

    fn cli(&self) -> String {
        let name = if self.system == InitSystem::Windows {
            "fe.exe"
        } else {
            "fe"
        };
        self.bin_dir.join(name).to_string_lossy().to_string()
    }

    fn home_str(&self) -> String {
        self.home.to_string_lossy().to_string()
    }

    pub fn unit_path(&self) -> PathBuf {
        match self.system {
            InitSystem::Systemd => {
                PathBuf::from(format!("/etc/systemd/system/{}.service", self.service_name))
            }
            InitSystem::Upstart => PathBuf::from(format!("/etc/init/{}.conf", self.service_name)),
            InitSystem::Launchd => PathBuf::from(format!(
                "/Library/LaunchDaemons/dev.ferrite.{}.plist",
                self.service_name
            )),
            InitSystem::OpenRc => PathBuf::from(format!("/etc/init.d/{}", self.service_name)),
            InitSystem::Rcd => PathBuf::from(format!("/usr/local/etc/rc.d/{}", self.service_name)),
            InitSystem::SystemV => PathBuf::from(format!("/etc/init.d/{}", self.service_name)),
            // The task file lives in the Ferrite home, so writing it needs no
            // administrator rights. `schtasks` reads it once, at creation.
            InitSystem::Windows => self.home.join(format!("{}.xml", self.service_name)),
        }
    }

    pub fn generate(&self) -> String {
        match self.system {
            InitSystem::Systemd => self.systemd(),
            InitSystem::Upstart => self.upstart(),
            InitSystem::Launchd => self.launchd(),
            InitSystem::OpenRc => self.openrc(),
            InitSystem::Rcd => self.rcd(),
            InitSystem::SystemV => self.sysv(),
            InitSystem::Windows => self.windows(),
        }
    }

    /// Bytes for the unit file. A Windows task file must be UTF-16.
    pub fn unit_bytes(&self) -> Vec<u8> {
        let unit = self.generate();
        if self.system == InitSystem::Windows {
            let mut bytes = vec![0xFF, 0xFE];
            for code in unit.encode_utf16() {
                bytes.extend_from_slice(&code.to_le_bytes());
            }
            bytes
        } else {
            unit.into_bytes()
        }
    }

    pub fn install_command(&self) -> String {
        match self.system {
            InitSystem::Systemd => format!(
                "sudo systemctl daemon-reload && sudo systemctl enable --now {}",
                self.service_name
            ),
            InitSystem::Upstart => format!(
                "sudo initctl reload-configuration && sudo start {}",
                self.service_name
            ),
            InitSystem::Launchd => format!("sudo launchctl load -w {}", self.unit_path().display()),
            InitSystem::OpenRc => format!(
                "sudo rc-update add {} default && sudo rc-service {} start",
                self.service_name, self.service_name
            ),
            InitSystem::Rcd => format!(
                "sudo sysrc {}_enable=YES && sudo service {} start",
                self.service_name, self.service_name
            ),
            InitSystem::SystemV => format!(
                "sudo update-rc.d {} defaults && sudo service {} start",
                self.service_name, self.service_name
            ),
            InitSystem::Windows => format!(
                "schtasks /Create /TN \"{}\" /XML \"{}\" /F && schtasks /Run /TN \"{}\"",
                self.service_name,
                self.unit_path().display(),
                self.service_name
            ),
        }
    }

    /// Register the unit for the next boot without starting it now. Used when
    /// a daemon already runs (takeover), so no second daemon is spawned.
    pub fn enable_command(&self) -> Option<String> {
        Some(match self.system {
            InitSystem::Systemd => format!(
                "sudo systemctl daemon-reload && sudo systemctl enable {}",
                self.service_name
            ),
            InitSystem::Upstart => "sudo initctl reload-configuration".to_string(),
            // A plist in /Library/LaunchDaemons loads at boot; `launchctl load`
            // would start it now.
            InitSystem::Launchd => return None,
            InitSystem::OpenRc => format!("sudo rc-update add {} default", self.service_name),
            InitSystem::Rcd => format!("sudo sysrc {}_enable=YES", self.service_name),
            InitSystem::SystemV => format!("sudo update-rc.d {} defaults", self.service_name),
            // A created task starts at the next logon, so this is enough.
            InitSystem::Windows => format!(
                "schtasks /Create /TN \"{}\" /XML \"{}\" /F",
                self.service_name,
                self.unit_path().display()
            ),
        })
    }

    pub fn uninstall_command(&self) -> String {
        match self.system {
            InitSystem::Systemd => format!(
                "sudo systemctl disable --now {} && sudo rm -f {}",
                self.service_name,
                self.unit_path().display()
            ),
            InitSystem::Upstart => format!(
                "sudo stop {} && sudo rm -f {}",
                self.service_name,
                self.unit_path().display()
            ),
            InitSystem::Launchd => format!(
                "sudo launchctl unload -w {} && sudo rm -f {}",
                self.unit_path().display(),
                self.unit_path().display()
            ),
            InitSystem::OpenRc => format!(
                "sudo rc-service {} stop && sudo rc-update del {} default && sudo rm -f {}",
                self.service_name,
                self.service_name,
                self.unit_path().display()
            ),
            InitSystem::Rcd => format!(
                "sudo service {} stop && sudo rm -f {}",
                self.service_name,
                self.unit_path().display()
            ),
            InitSystem::SystemV => format!(
                "sudo service {} stop && sudo rm -f {}",
                self.service_name,
                self.unit_path().display()
            ),
            InitSystem::Windows => {
                format!("schtasks /Delete /TN \"{}\" /F", self.service_name)
            }
        }
    }

    fn systemd(&self) -> String {
        format!(
            "[Unit]\n\
             Description=Ferrite process manager ({service})\n\
             After=network.target\n\
             \n\
             [Service]\n\
             Type=simple\n\
             User={user}\n\
             Environment=FERRITE_HOME={home}\n\
             Environment=PATH={bin}:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\n\
             ExecStart={daemon}\n\
             ExecStartPost=-{cli} resurrect\n\
             Restart=on-failure\n\
             RestartSec=2\n\
             KillMode=process\n\
             LimitNOFILE=65535\n\
             \n\
             [Install]\n\
             WantedBy=multi-user.target\n",
            service = self.service_name,
            user = self.user,
            home = self.home_str(),
            bin = self.bin_dir.display(),
            daemon = self.daemon(),
            cli = self.cli(),
        )
    }

    fn launchd(&self) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\">\n\
             <dict>\n\
             \x20 <key>Label</key>\n\
             \x20 <string>dev.ferrite.{service}</string>\n\
             \x20 <key>ProgramArguments</key>\n\
             \x20 <array>\n\
             \x20   <string>/bin/sh</string>\n\
             \x20   <string>-c</string>\n\
             \x20   <string>{cli} resurrect; exec {daemon}</string>\n\
             \x20 </array>\n\
             \x20 <key>RunAtLoad</key>\n\
             \x20 <true/>\n\
             \x20 <key>KeepAlive</key>\n\
             \x20 <true/>\n\
             \x20 <key>EnvironmentVariables</key>\n\
             \x20 <dict>\n\
             \x20   <key>FERRITE_HOME</key>\n\
             \x20   <string>{home}</string>\n\
             \x20 </dict>\n\
             \x20 <key>StandardOutPath</key>\n\
             \x20 <string>{home}/ferrite.log</string>\n\
             \x20 <key>StandardErrorPath</key>\n\
             \x20 <string>{home}/ferrite.log</string>\n\
             </dict>\n\
             </plist>\n",
            service = self.service_name,
            cli = self.cli(),
            daemon = self.daemon(),
            home = self.home_str(),
        )
    }

    fn upstart(&self) -> String {
        format!(
            "# Ferrite process manager\n\
             description \"ferrite process manager\"\n\
             start on filesystem or runlevel [2345]\n\
             stop on shutdown\n\
             respawn\n\
             respawn limit 10 5\n\
             setuid {user}\n\
             env FERRITE_HOME={home}\n\
             exec {daemon}\n",
            user = self.user,
            home = self.home_str(),
            daemon = self.daemon(),
        )
    }

    fn openrc(&self) -> String {
        format!(
            "#!/sbin/openrc-run\n\
             name=\"{service}\"\n\
             description=\"Ferrite process manager\"\n\
             command=\"{daemon}\"\n\
             command_user=\"{user}\"\n\
             command_background=true\n\
             pidfile=\"/run/{service}.pid\"\n\
             export FERRITE_HOME=\"{home}\"\n\
             depend() {{ need net }}\n",
            service = self.service_name,
            daemon = self.daemon(),
            user = self.user,
            home = self.home_str(),
        )
    }

    fn rcd(&self) -> String {
        format!(
            "#!/bin/sh\n\
             # PROVIDE: {service}\n\
             # REQUIRE: LOGIN NETWORKING\n\
             # KEYWORD: shutdown\n\
             . /etc/rc.subr\n\
             name=\"{service}\"\n\
             rcvar=\"{service}_enable\"\n\
             command=\"{daemon}\"\n\
             command_args=\"\"\n\
             export FERRITE_HOME=\"{home}\"\n\
             load_rc_config $name\n\
             run_rc_command \"$1\"\n",
            service = self.service_name,
            daemon = self.daemon(),
            home = self.home_str(),
        )
    }

    fn sysv(&self) -> String {
        format!(
            "#!/bin/sh\n\
             ### BEGIN INIT INFO\n\
             # Provides:          {service}\n\
             # Required-Start:    $network $remote_fs\n\
             # Required-Stop:     $network $remote_fs\n\
             # Default-Start:     2 3 4 5\n\
             # Default-Stop:      0 1 6\n\
             # Short-Description: Ferrite process manager\n\
             ### END INIT INFO\n\
             DAEMON=\"{daemon}\"\n\
             NAME=\"{service}\"\n\
             export FERRITE_HOME=\"{home}\"\n\
             case \"$1\" in\n\
             \x20 start) su -s /bin/sh {user} -c \"$DAEMON\" & echo \"$NAME started\" ;;\n\
             \x20 stop) \"{cli}\" kill ;;\n\
             \x20 restart) \"{cli}\" update ;;\n\
             \x20 status) \"{cli}\" ping ;;\n\
             \x20 *) echo \"usage: $0 {{start|stop|restart|status}}\" ; exit 1 ;;\n\
             esac\n",
            service = self.service_name,
            daemon = self.daemon(),
            home = self.home_str(),
            user = self.user,
            cli = self.cli(),
        )
    }

    /// Task Scheduler task: start the daemon at boot or at logon, then restore
    /// the apps.
    ///
    /// Task Scheduler runs the actions of one task one after the other and
    /// waits for each action to exit. The daemon never exits, so a second
    /// action that called `fe resurrect` would never run. The action sets
    /// `FERRITE_RESURRECT` instead, and the daemon restores the dump itself
    /// after it binds its ports.
    fn windows(&self) -> String {
        let trigger = if self.boot {
            "  <Triggers>\n    <BootTrigger>\n      <Enabled>true</Enabled>\n      <Delay>PT15S</Delay>\n    </BootTrigger>\n  </Triggers>\n"
        } else {
            "  <Triggers>\n    <LogonTrigger>\n      <Enabled>true</Enabled>\n    </LogonTrigger>\n  </Triggers>\n"
        };
        // A boot trigger needs an account that exists without a logon.
        let principals = if self.boot {
            "  <Principals>\n    <Principal id=\"Author\">\n      <UserId>S-1-5-18</UserId>\n      <RunLevel>HighestAvailable</RunLevel>\n    </Principal>\n  </Principals>\n"
        } else {
            ""
        };
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n\
             <Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\n\
             \x20 <RegistrationInfo>\n\
             \x20   <Description>Ferrite process manager</Description>\n\
             \x20   <URI>\\{service}</URI>\n\
             \x20 </RegistrationInfo>\n\
             {indented_trigger}\
             {indented_principals}\
             \x20 <Settings>\n\
             \x20   <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\n\
             \x20   <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\n\
             \x20   <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\n\
             \x20   <StartWhenAvailable>true</StartWhenAvailable>\n\
             \x20   <Hidden>true</Hidden>\n\
             \x20   <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\n\
             \x20   <RestartOnFailure>\n\
             \x20     <Interval>PT1M</Interval>\n\
             \x20     <Count>3</Count>\n\
             \x20   </RestartOnFailure>\n\
             \x20   <Enabled>true</Enabled>\n\
             \x20 </Settings>\n\
             \x20 <Actions Context=\"Author\">\n\
             \x20   <Exec>\n\
             \x20     <Command>cmd.exe</Command>\n\
             \x20     <Arguments>/C set \"FERRITE_HOME={home}\" &amp;&amp; set \"FERRITE_RESURRECT=1\" &amp;&amp; \"{daemon}\"</Arguments>\n\
             \x20   </Exec>\n\
             \x20 </Actions>\n\
             </Task>\n",
            service = self.service_name,
            home = self.home_str(),
            daemon = self.daemon(),
            indented_trigger = trigger,
            indented_principals = principals,
        )
    }
}

/// Boot entries written by `pm2 startup` for this user. PM2 has no query for
/// this, so check its known unit names; the caller only uses them to decide
/// whether Ferrite should take the boot slot over.
pub fn pm2_autostart_files(system: InitSystem, user: &str) -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match system {
        InitSystem::Systemd => {
            let mut files = vec![PathBuf::from(format!(
                "/etc/systemd/system/pm2-{user}.service"
            ))];
            if let Some(home) = &home {
                files.push(home.join(format!(".config/systemd/user/pm2-{user}.service")));
            }
            files
        }
        InitSystem::Upstart => vec![
            PathBuf::from(format!("/etc/init.d/pm2-{user}")),
            PathBuf::from("/etc/init.d/pm2-init.sh"),
        ],
        InitSystem::Launchd => {
            let mut files = Vec::new();
            if let Some(home) = &home {
                // PM2 writes `pm2.<user>.plist`; older versions used PM2.plist.
                files.push(home.join(format!("Library/LaunchAgents/pm2.{user}.plist")));
                files.push(home.join("Library/LaunchAgents/PM2.plist"));
            }
            files
        }
        InitSystem::OpenRc => vec![PathBuf::from("/etc/init.d/pm2")],
        InitSystem::SystemV => vec![PathBuf::from(format!("/etc/init.d/pm2-{user}"))],
        InitSystem::Rcd => vec![PathBuf::from(format!("/usr/local/etc/rc.d/pm2_{user}"))],
        // `sc` has no stable unit name to check; there is nothing to detect.
        InitSystem::Windows => Vec::new(),
    }
}

/// True when PM2 left a boot entry for this user on this machine.
pub fn pm2_autostart_configured(system: InitSystem, user: &str) -> bool {
    pm2_autostart_files(system, user)
        .iter()
        .any(|path| path.exists())
}

fn ferrite_proto_paths_home() -> PathBuf {
    // Avoid a dependency cycle: resolve the same way ferrite-proto does.
    for key in ["FERRITE_HOME", "PM2_HOME"] {
        if let Ok(value) = std::env::var(key) {
            if !value.is_empty() {
                return PathBuf::from(value);
            }
        }
    }
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".ferrite")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(system: InitSystem) -> StartupOptions {
        StartupOptions {
            system,
            user: "deploy".into(),
            home: PathBuf::from("/var/lib/ferrite"),
            service_name: "ferrite".into(),
            bin_dir: PathBuf::from("/usr/local/bin"),
            boot: false,
        }
    }

    fn boot_opts() -> StartupOptions {
        let mut options = opts(InitSystem::Windows);
        options.boot = true;
        options
    }

    #[test]
    fn parses_names() {
        assert_eq!(
            InitSystem::from_str("systemd").unwrap(),
            InitSystem::Systemd
        );
        assert_eq!(
            InitSystem::from_str("launchd").unwrap(),
            InitSystem::Launchd
        );
        assert!(InitSystem::from_str("nope").is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn systemd_unit_is_valid() {
        let unit = opts(InitSystem::Systemd).generate();
        assert!(unit.contains("[Unit]"));
        assert!(unit.contains("ExecStart=/usr/local/bin/fe-daemon"));
        assert!(unit.contains("WantedBy=multi-user.target"));
        assert!(unit.contains("FERRITE_HOME=/var/lib/ferrite"));
    }

    #[test]
    fn launchd_plist_loads() {
        let plist = opts(InitSystem::Launchd).generate();
        assert!(plist.contains("<key>Label</key>"));
        assert!(plist.contains("dev.ferrite.ferrite"));
        assert!(plist.trim_end().ends_with("</plist>"));
    }

    #[test]
    fn pm2_autostart_names_match_pm2() {
        let systemd = pm2_autostart_files(InitSystem::Systemd, "deploy");
        assert!(systemd.iter().any(|p| p.ends_with("pm2-deploy.service")));
        let launchd = pm2_autostart_files(InitSystem::Launchd, "deploy");
        assert!(launchd.iter().any(|p| p.ends_with("pm2.deploy.plist")));
        assert!(
            pm2_autostart_files(InitSystem::OpenRc, "deploy")
                .iter()
                .any(|p| p.ends_with("pm2"))
        );
        assert!(
            pm2_autostart_files(InitSystem::Rcd, "deploy")
                .iter()
                .any(|p| p.ends_with("pm2_deploy"))
        );
        assert!(pm2_autostart_files(InitSystem::Windows, "deploy").is_empty());
    }

    #[test]
    fn pm2_autostart_is_detected_in_the_user_agent_dir() {
        let home = std::env::temp_dir().join(format!("ferrite-pm2a-{}", std::process::id()));
        let agents = home.join("Library/LaunchAgents");
        std::fs::create_dir_all(&agents).unwrap();
        std::fs::write(agents.join("pm2.testuser.plist"), "").unwrap();
        let old = std::env::var_os("HOME");
        // SAFETY: this test only reads HOME through `pm2_autostart_configured`.
        unsafe { std::env::set_var("HOME", &home) };
        let found = pm2_autostart_configured(InitSystem::Launchd, "testuser");
        // SAFETY: this restores the value read before the test changed it.
        unsafe {
            match old {
                Some(value) => std::env::set_var("HOME", value),
                None => std::env::remove_var("HOME"),
            }
        }
        assert!(found);
    }

    #[test]
    fn enable_commands_do_not_start_a_second_service() {
        let systemd = opts(InitSystem::Systemd).enable_command().unwrap();
        assert!(systemd.contains("systemctl enable ferrite"));
        assert!(!systemd.contains("--now"));
        assert!(opts(InitSystem::Launchd).enable_command().is_none());
    }

    #[test]
    fn windows_task_starts_daemon_at_logon() {
        let xml = opts(InitSystem::Windows).generate();
        assert!(xml.contains("<LogonTrigger>"));
        assert!(xml.contains("fe-daemon.exe"));
        assert!(xml.contains("FERRITE_RESURRECT=1"));
        assert!(xml.contains("FERRITE_HOME=/var/lib/ferrite"));
        assert!(xml.contains("&amp;&amp;"));
        assert!(xml.trim_end().ends_with("</Task>"));
        assert!(!xml.contains("not implemented"));
    }

    #[test]
    fn windows_task_uses_one_action_that_restores_the_dump() {
        let xml = opts(InitSystem::Windows).generate();
        // Task Scheduler waits for an action to exit before it starts the
        // next one, and the daemon never exits.
        assert_eq!(xml.matches("<Exec>").count(), 1);
        // No second action that calls the CLI.
        assert!(!xml.contains("fe.exe resurrect"));
        let action = xml
            .split("<Arguments>")
            .nth(1)
            .unwrap()
            .split("</Arguments>")
            .next()
            .unwrap();
        assert!(action.contains("set \"FERRITE_HOME="), "{action}");
        assert!(action.contains("set \"FERRITE_RESURRECT=1\""), "{action}");
        assert!(action.trim_end().ends_with("fe-daemon.exe\""), "{action}");
    }

    #[test]
    fn windows_boot_task_runs_as_system() {
        let xml = boot_opts().generate();
        assert!(xml.contains("<BootTrigger>"));
        assert!(!xml.contains("<LogonTrigger>"));
        assert!(xml.contains("<UserId>S-1-5-18</UserId>"));
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<Delay>PT15S</Delay>"));
    }

    #[test]
    fn windows_logon_task_stays_interactive() {
        let xml = opts(InitSystem::Windows).generate();
        assert!(xml.contains("<LogonTrigger>"));
        assert!(!xml.contains("<BootTrigger>"));
        assert!(!xml.contains("S-1-5-18"));
    }

    #[test]
    fn privilege_notes_name_the_rights() {
        let logon = opts(InitSystem::Windows).privilege_note();
        assert!(logon.contains("deploy"));
        assert!(logon.contains("elevated"));
        let boot = boot_opts().privilege_note();
        assert!(boot.contains("LocalSystem"));
        assert!(boot.contains("administrator"));
        assert!(opts(InitSystem::Systemd).privilege_note().is_empty());
    }

    #[test]
    fn windows_task_file_is_utf16() {
        let bytes = opts(InitSystem::Windows).unit_bytes();
        assert_eq!(&bytes[..2], &[0xFF, 0xFE]);
        let codes: Vec<u16> = bytes[2..]
            .chunks(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let text = String::from_utf16(&codes).unwrap();
        assert!(text.contains("<Task version=\"1.2\""));
    }

    #[test]
    fn windows_commands_use_schtasks() {
        let options = opts(InitSystem::Windows);
        assert!(options.install_command().contains("schtasks /Create"));
        assert!(options.install_command().contains("schtasks /Run"));
        let enable = options.enable_command().unwrap();
        assert!(enable.contains("schtasks /Create"));
        assert!(!enable.contains("schtasks /Run"));
        assert!(options.uninstall_command().contains("schtasks /Delete"));
        assert!(options.unit_path().ends_with("ferrite.xml"));
    }

    #[test]
    fn install_commands_mention_service() {
        for system in [
            InitSystem::Systemd,
            InitSystem::Upstart,
            InitSystem::OpenRc,
            InitSystem::Rcd,
            InitSystem::SystemV,
            InitSystem::Windows,
        ] {
            let cmd = opts(system).install_command();
            assert!(cmd.contains("ferrite"), "{system:?} -> {cmd}");
        }
    }
}
