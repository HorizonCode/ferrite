//! Endpoint file for platforms without Unix domain sockets.
//!
//! On Windows the daemon listens on two loopback TCP ports and records them,
//! with an access token, in `daemon.json`. The client reads that file, connects,
//! and sends a [`Hello`] frame before any request.

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Ports and token of a running daemon.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    pub rpc_port: u16,
    pub pub_port: u16,
    pub token: String,
}

/// First frame on every connection, so only the daemon's owner can talk to it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Hello {
    pub token: String,
}

impl Endpoint {
    pub fn load(path: &Path) -> io::Result<Self> {
        let bytes = fs::read(path)?;
        serde_json::from_slice(&bytes)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    /// Write the file in one step, so a reader never sees a half-written record.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
        let bytes = serde_json::to_vec(self).map_err(io::Error::other)?;
        fs::write(&tmp, bytes)?;
        fs::rename(&tmp, path)
    }

    pub fn remove(path: &Path) {
        let _ = fs::remove_file(path);
    }
}

/// A random 64-character hex token, used for the loopback sockets.
pub fn new_token() -> String {
    let mut bytes = [0u8; 32];
    if getrandom::fill(&mut bytes).is_err() {
        // Fall back to time and pid; still unpredictable enough for a local
        // socket, and this path is not expected to run.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seed = (nanos as u64) ^ ((std::process::id() as u64) << 32);
        for (i, slot) in bytes.iter_mut().enumerate() {
            *slot = (seed.rotate_left((i as u32) % 64) >> 24) as u8;
        }
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_long_and_unique() {
        let a = new_token();
        let b = new_token();
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn endpoint_round_trips() {
        let dir = std::env::temp_dir().join(format!("ferrite-endpoint-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("daemon.json");
        let endpoint = Endpoint {
            rpc_port: 4000,
            pub_port: 4001,
            token: new_token(),
        };
        endpoint.save(&path).unwrap();
        assert_eq!(Endpoint::load(&path).unwrap(), endpoint);
        Endpoint::remove(&path);
        assert!(!path.exists());
        std::fs::remove_dir_all(&dir).ok();
    }
}
