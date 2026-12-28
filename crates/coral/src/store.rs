//! where things are kept, and how they are written: whole or not at all
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Serialize, de::DeserializeOwned};

use crate::model::home;

pub fn user_dir(name: &str) -> Option<PathBuf> {
    let t = fs::read_to_string(config_home().join("user-dirs.dirs")).ok()?;
    let v = t.lines().find_map(|l| {
        l.trim()
            .strip_prefix(&format!("XDG_{name}_DIR="))
            .map(|v| v.trim_matches('"').to_string())
    })?;
    Some(match v.strip_prefix("$HOME") {
        Some(r) => home().join(r.trim_start_matches('/')),
        None => PathBuf::from(v),
    })
}

fn dir(var: &str, or: &str) -> PathBuf {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(or))
}
pub fn config_home() -> PathBuf {
    dir("XDG_CONFIG_HOME", ".config")
}
pub fn state_home() -> PathBuf {
    dir("XDG_STATE_HOME", ".local/state")
}
/// what somebody chose in one of our programs
pub fn config_dir(app: &str) -> PathBuf {
    config_home().join("reef").join(app)
}
/// what one of our programs remembers
pub fn state_dir(app: &str) -> PathBuf {
    state_home().join("reef").join(app)
}
pub fn cache_home() -> PathBuf {
    dir("XDG_CACHE_HOME", ".cache")
}

pub fn read<T: DeserializeOwned + Default>(p: &Path) -> T {
    let Ok(t) = fs::read_to_string(p) else {
        return T::default();
    };
    serde_json::from_str(&t).unwrap_or_else(|e| {
        eprintln!("{}: {e}; kept as .broken", p.display());
        fs::copy(p, p.with_extension("json.broken")).ok();
        T::default()
    })
}

/// whole or not at all; through a link into the file it names
pub fn write<T: Serialize>(p: &Path, v: &T) {
    let p = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if let Some(d) = p.parent() {
        fs::create_dir_all(d).ok();
    }
    let tmp = p.with_extension("json.new");
    if let Ok(t) = serde_json::to_string_pretty(v)
        && fs::write(&tmp, t).is_ok()
    {
        fs::rename(&tmp, &p).ok();
    }
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.is_dir() {
        return fs::copy(from, to).map(|_| ());
    }
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)?.flatten() {
        copy(&e.path(), &to.join(e.file_name()))?
    }
    Ok(())
}

/// Takes over what the program kept under an older name: a file or a folder is copied once, and only when there is nothing
/// in the new place yet. The old one stays as it was. True when something was copied.
pub fn adopt(old: &Path, new: &Path) -> bool {
    if fs::symlink_metadata(new).is_ok() || !old.exists() {
        return false;
    }
    let Some(d) = new.parent() else { return false };
    let tmp = d.join(format!(
        ".{}.{}.new",
        new.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    let r = fs::create_dir_all(d)
        .and_then(|_| copy(old, &tmp))
        .and_then(|_| fs::rename(&tmp, new));
    if let Err(e) = &r {
        eprintln!("{} was not taken over: {e}", old.display());
        if tmp.is_dir() {
            fs::remove_dir_all(&tmp).ok();
        } else {
            fs::remove_file(&tmp).ok();
        }
    }
    r.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn older_names_are_copied_once() {
        let d = std::env::temp_dir().join(format!("reef-coral-adopt-{}", std::process::id()));
        fs::create_dir_all(d.join("old/deep")).unwrap();
        fs::write(d.join("old/deep/a.json"), "1").unwrap();
        assert!(!adopt(&d.join("none"), &d.join("new/none")));
        assert!(adopt(&d.join("old"), &d.join("new/books")));
        assert_eq!(
            fs::read_to_string(d.join("new/books/deep/a.json")).unwrap(),
            "1"
        );
        // what is there already is never touched, and the old one stays
        fs::write(d.join("old/deep/a.json"), "2").unwrap();
        assert!(!adopt(&d.join("old"), &d.join("new/books")));
        assert!(adopt(&d.join("old/deep/a.json"), &d.join("new/a.json")));
        assert_eq!(
            (
                fs::read_to_string(d.join("new/books/deep/a.json")).unwrap(),
                fs::read_to_string(d.join("new/a.json")).unwrap()
            ),
            ("1".into(), "2".into())
        );
        assert_eq!(fs::read_dir(d.join("new")).unwrap().count(), 2);
        fs::remove_dir_all(d).unwrap();
    }
}
