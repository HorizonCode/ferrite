//! Embedded text assets: the Node cluster/IPC wrapper and file templates.

pub const NODE_WRAPPER: &str = include_str!("../assets/node_wrapper.js");
pub const ECOSYSTEM_JS: &str = include_str!("../assets/ecosystem.config.js");
pub const ECOSYSTEM_JSON: &str = include_str!("../assets/ecosystem.config.json");
pub const MODULE_INDEX_JS: &str = include_str!("../assets/module_index.js");
pub const MODULE_PACKAGE_JSON: &str = include_str!("../assets/module_package.json");

/// Prefix used by the wrapper on stdout for control messages.
pub const CONTROL_SENTINEL: &str = "\u{1e}FE:";

mod web_bundle {
    include!(concat!(env!("OUT_DIR"), "/web_assets.rs"));
}

/// Look up a built web UI file (`index.html`, `assets/index-*.js`, ...).
pub fn web_asset(path: &str) -> Option<(&'static [u8], &'static str)> {
    let path = path.trim_start_matches('/');
    web_bundle::WEB_ASSETS
        .iter()
        .find(|(name, _, _)| *name == path)
        .map(|(_, body, mime)| (*body, *mime))
}

/// The SPA entry document, when the UI has been built.
pub fn web_index() -> Option<&'static [u8]> {
    web_asset("index.html").map(|(body, _)| body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapper_mentions_cluster_and_sentinel() {
        assert!(NODE_WRAPPER.contains("cluster"));
        assert!(NODE_WRAPPER.contains("\\u001eFE:") || NODE_WRAPPER.contains("SENTINEL"));
    }

    #[test]
    fn web_bundle_is_embedded() {
        let index = web_index().expect("index.html is embedded");
        assert!(String::from_utf8_lossy(index).contains("id=\"app\""));
        assert!(web_bundle::WEB_ASSETS.iter().any(|(name, body, mime)| {
            name.ends_with(".js") && !body.is_empty() && mime.starts_with("text/javascript")
        }));
        assert!(web_bundle::WEB_ASSETS
            .iter()
            .any(|(name, _, _)| { name.starts_with("assets/") && name.ends_with(".css") }));
        assert!(web_asset("missing-file.js").is_none());
    }

    #[test]
    fn templates_are_non_empty() {
        assert!(ECOSYSTEM_JS.contains("apps"));
        assert!(ECOSYSTEM_JSON.contains("apps"));
        assert!(MODULE_INDEX_JS.contains("export") || MODULE_INDEX_JS.contains("module"));
    }
}
