//! Parse realistic PM2 dumps captured from `pm2 save`.

use std::path::PathBuf;

use ferrite_proto::config::ExecMode;
use ferrite_proto::pm2::{self, LogKind};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn parses_cluster_workers_as_one_app_with_instance_logs() {
    let dump = pm2::load_dump(&fixture("pm2-cluster-dump.pm2")).unwrap();
    assert!(dump.modules.is_empty());
    assert!(dump.warnings.is_empty(), "{:?}", dump.warnings);
    assert_eq!(dump.apps.len(), 2);

    let api = dump
        .apps
        .iter()
        .find(|app| app.options.app_name() == "api")
        .expect("api app");
    assert_eq!(api.options.exec_mode, ExecMode::Cluster);
    assert_eq!(api.options.resolved_instances(), 2);
    assert!(api.options.is_wrapper_cluster());
    assert_eq!(api.options.script, "/srv/api/server.js");
    assert_eq!(api.options.cwd.as_deref(), Some("/srv/api"));
    assert_eq!(
        api.options.env.get("NODE_ENV").map(String::as_str),
        Some("production")
    );
    assert!(!api.options.env.contains_key("NODE_APP_INSTANCE"));
    assert!(!api.options.env.contains_key("pm_id"));
    assert!(!api.options.env.contains_key("unique_id"));

    let out: Vec<_> = api
        .logs
        .iter()
        .filter(|log| log.kind == LogKind::Out)
        .collect();
    let err: Vec<_> = api
        .logs
        .iter()
        .filter(|log| log.kind == LogKind::Err)
        .collect();
    assert_eq!(out.len(), 2);
    assert_eq!(err.len(), 2);
    assert_eq!(out[0].instance, Some(0));
    assert_eq!(out[1].instance, Some(1));
    assert!(out[0].path.ends_with("api-out-0.log"));
    assert!(out[1].path.ends_with("api-out-1.log"));
    assert!(err[0].path.ends_with("api-error-0.log"));
    assert!(err[1].path.ends_with("api-error-1.log"));

    let worker = dump
        .apps
        .iter()
        .find(|app| app.options.app_name() == "worker")
        .expect("worker app");
    assert_eq!(worker.options.exec_mode, ExecMode::Fork);
    assert_eq!(worker.options.resolved_instances(), 1);
    assert!(!worker.options.is_wrapper_cluster());
    assert_eq!(worker.options.args, vec!["--queue", "default"]);
    assert_eq!(worker.logs.len(), 2);
    assert!(worker.logs.iter().all(|log| log.instance == Some(0)));
}

#[test]
fn separates_pm2_modules_from_importable_apps() {
    let path = fixture("pm2-modules-dump.pm2");
    let dump = pm2::load_dump(&path).unwrap();
    assert_eq!(dump.apps.len(), 1);
    assert_eq!(dump.apps[0].options.app_name(), "web");
    assert_eq!(dump.modules.len(), 2);

    let logrotate = dump
        .modules
        .iter()
        .find(|module| module.name == "pm2-logrotate")
        .expect("logrotate module");
    assert!(logrotate.logrotate);
    assert_eq!(logrotate.version.as_deref(), Some("3.0.0"));

    let monit = dump
        .modules
        .iter()
        .find(|module| module.name == "pm2-server-monit")
        .expect("server monit module");
    assert!(!monit.logrotate);

    // The convenience loader used by older callers still yields apps only.
    let apps = pm2::load(&path).unwrap();
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].app_name(), "web");
}
