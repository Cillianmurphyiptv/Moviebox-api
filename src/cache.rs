use serde::{Serialize, de::DeserializeOwned};
use std::path::Path;
use md5::{Md5, Digest};

pub fn md5_hex_bytes(bytes: &[u8]) -> String { Md5::digest(bytes).iter().map(|b| format!("{b:02x}")).collect() }
fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()
}
pub fn get_typed_cache<T: DeserializeOwned>(path: &Path, max_age: u64) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > 262144 { return None; }
    let envelope: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let created = envelope.get("created")?.as_u64()?;
    let ttl = envelope.get("ttl")?.as_u64()?.min(max_age);
    if created > now() || now().saturating_sub(created) >= ttl { return None; }
    serde_json::from_value(envelope.get("value")?.clone()).ok()
}
pub fn set_typed_cache<T: Serialize>(path: &Path, ttl: u64, value: &T) {
    let envelope = serde_json::json!({"created":now(), "ttl":ttl, "value":value});
    let Ok(bytes) = serde_json::to_vec(&envelope) else { return; };
    if let Some(parent) = path.parent() { if std::fs::create_dir_all(parent).is_err() { return; } }
    let temporary = path.with_extension("tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)] {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    use std::io::Write;
    if let Ok(mut file) = options.open(&temporary) {
        if file.write_all(&bytes).is_ok() && file.sync_all().is_ok() {
            let _ = std::fs::rename(&temporary, path);
        }
    }
}
