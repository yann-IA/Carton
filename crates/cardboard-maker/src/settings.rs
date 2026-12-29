//! API keys the person chose to keep, in a file only they can read. Plain text, like the
//! configuration of most command-line tools: the page says so.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

#[derive(Default, Serialize, Deserialize)]
pub struct Settings {
    /// By server address, so that a key never goes to another server.
    #[serde(default)]
    pub keys: BTreeMap<String, String>,
}

pub fn path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("CARDBOARD_MAKER_CONFIG") {
        return Some(p.into());
    }
    let var = |n: &str| std::env::var_os(n).map(PathBuf::from);
    let dir = if cfg!(windows) {
        var("APPDATA")?
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Application Support")
    } else {
        var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config")))?
    };
    Some(dir.join("Cardboard Maker").join("settings.json"))
}

impl Settings {
    pub fn load() -> Settings {
        path()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = path().ok_or(std::io::ErrorKind::NotFound)?;
        std::fs::create_dir_all(path.parent().unwrap_or(&path))?;
        let tmp = path.with_extension("tmp");
        let _ = std::fs::remove_file(&tmp);
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        let mut f = o.open(&tmp)?;
        f.write_all(&serde_json::to_vec_pretty(self)?)?;
        f.sync_all()?;
        std::fs::rename(&tmp, &path)
    }

    /// Keep `key` for this server, or forget it.
    pub fn set(&mut self, url: &str, key: Option<&str>) -> std::io::Result<()> {
        let old = self.keys.get(url).cloned();
        if old.as_deref() == key {
            return Ok(());
        }
        match key {
            Some(k) => self.keys.insert(url.into(), k.into()),
            None => self.keys.remove(url),
        };
        self.save()
    }
}
