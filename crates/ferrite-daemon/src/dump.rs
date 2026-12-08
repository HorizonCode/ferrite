//! `save` / `resurrect` persistence.

use std::io;
use std::path::Path;

use ferrite_proto::config::StartOptions;
use ferrite_proto::paths::Paths;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DumpApp {
    #[serde(default)]
    pub module: bool,
    pub opts: StartOptions,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DumpFile {
    pub version: u32,
    pub saved_at: i64,
    #[serde(default)]
    pub apps: Vec<DumpApp>,
}

pub fn save(paths: &Paths, apps: Vec<DumpApp>) -> io::Result<()> {
    let dump = DumpFile {
        version: 1,
        saved_at: ferrite_proto::util::now_ms(),
        apps,
    };
    let text = serde_json::to_string_pretty(&dump).map_err(io::Error::other)?;
    let path = paths.dump_file();
    if path.exists() {
        let _ = std::fs::copy(&path, paths.dump_backup());
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, path)
}

pub fn load(paths: &Paths) -> io::Result<DumpFile> {
    let path = paths.dump_file();
    let text = std::fs::read_to_string(&path)?;
    serde_json::from_str(&text).map_err(io::Error::other)
}

pub fn load_path(path: &Path) -> io::Result<DumpFile> {
    let text = std::fs::read_to_string(path)?;
    serde_json::from_str(&text).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_and_load_round_trip() {
        let dir = std::env::temp_dir().join(format!(
            "ferrite-dump-{}-{}",
            std::process::id(),
            ferrite_proto::util::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = Paths::at(&dir);
        paths.ensure().unwrap();

        let mut opts = StartOptions::new("./app.js");
        opts.name = Some("api".into());
        opts.args = vec!["--port".into(), "3000".into()];
        opts.env.insert("NODE_ENV".into(), "production".into());
        opts.instances = 4;
        opts.exec_mode = ferrite_proto::config::ExecMode::Cluster;

        save(
            &paths,
            vec![DumpApp {
                module: false,
                opts: opts.clone(),
            }],
        )
        .unwrap();
        // Saving twice keeps a backup.
        save(&paths, vec![]).unwrap();
        assert!(paths.dump_backup().exists());

        let loaded = load(&paths).unwrap();
        assert_eq!(loaded.apps.len(), 0);

        let dir2 = dir.join("again");
        std::fs::create_dir_all(&dir2).unwrap();
        let paths2 = Paths::at(&dir2);
        save(
            &paths2,
            vec![DumpApp {
                module: false,
                opts: opts.clone(),
            }],
        )
        .unwrap();
        let loaded = load(&paths2).unwrap();
        assert_eq!(loaded.apps[0].opts.name.as_deref(), Some("api"));
        assert_eq!(loaded.apps[0].opts.args, vec!["--port", "3000"]);
        assert_eq!(loaded.apps[0].opts.instances, 4);
        std::fs::remove_dir_all(&dir).ok();
    }
}
