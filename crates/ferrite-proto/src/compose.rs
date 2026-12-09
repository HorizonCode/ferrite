//! Compose file discovery. Ferrite hands the file to the engine CLI, so it does
//! not parse the YAML itself.

use std::path::Path;

/// Compose files searched when no file is given, in order.
pub const COMPOSE_FILES: [&str; 5] = [
    "compose.yaml",
    "compose.yml",
    "docker-compose.yaml",
    "docker-compose.yml",
    "container-compose.yaml",
];

/// True when the path looks like a Compose file: a known name, a `*.compose.*`
/// name, or a YAML file with a top-level `services:` block.
pub fn is_compose_file(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !(name.ends_with(".yml") || name.ends_with(".yaml")) {
        return false;
    }
    if COMPOSE_FILES.contains(&name.as_str()) || name.contains("compose") {
        return true;
    }
    std::fs::read_to_string(path)
        .map(|text| {
            text.lines()
                .any(|line| line == "services:" || line == "services: ")
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ferrite-compose-{tag}-{}-{}",
            std::process::id(),
            crate::util::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn known_names_are_compose_files() {
        let dir = temp_dir("known");
        for name in COMPOSE_FILES {
            let path = dir.join(name);
            std::fs::write(&path, "services: {}\n").unwrap();
            assert!(is_compose_file(&path), "{name}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn services_key_marks_a_custom_name() {
        let dir = temp_dir("services");
        let path = dir.join("stack.yml");
        std::fs::write(&path, "name: demo\nservices:\n  api:\n    image: alpine\n").unwrap();
        assert!(is_compose_file(&path));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn ecosystem_files_are_not_compose_files() {
        let dir = temp_dir("eco");
        let path = dir.join("ecosystem.config.yaml");
        std::fs::write(&path, "apps:\n  - script: ./a.sh\n").unwrap();
        assert!(!is_compose_file(&path));
        std::fs::remove_dir_all(&dir).ok();
    }
}
