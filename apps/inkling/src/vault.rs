//! the folder with the notes: plain files of markdown; the vault of obsidian is one too
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use coral::model::home;
use coral::store;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub path: PathBuf,
    pub name: String,
    pub at: SystemTime,
    pub text: String,
}

/// what is remembered between two starts
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub dir: Option<PathBuf>,
    pub dirs: Vec<PathBuf>,
    pub pins: Vec<PathBuf>,
    /// the links beside a note are folded away
    pub plain: bool,
    /// the plugins that are on; nothing: those that come with inkling
    pub plugins: Option<Vec<String>>,
    /// folders that are kept in step
    pub synced: Vec<PathBuf>,
    /// the notes a plugin has made: only these it may write anew
    pub made: BTreeMap<String, BTreeSet<PathBuf>>,
    /// obsidian was asked for its folders
    asked: bool,
}

impl Kept {
    fn file() -> PathBuf {
        store::state_dir("inkling").join("notes.json")
    }
    pub fn read() -> Kept {
        let mut k: Kept = store::read(&Self::file());
        if !k.asked {
            k.asked = true;
            for d in obsidian() {
                k.know(&d)
            }
            k.write()
        }
        k
    }
    pub fn write(&self) {
        store::write(&Self::file(), self)
    }
    pub fn know(&mut self, d: &Path) {
        if d != own() && !self.dirs.iter().any(|x| x == d) {
            self.dirs.push(d.into())
        }
    }
    /// the folders to choose from; there is always one
    pub fn folders(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = self.dirs.iter().filter(|p| p.is_dir()).cloned().collect();
        let own = own();
        if v.is_empty() || own.is_dir() || self.dir.as_ref() == Some(&own) {
            v.push(own)
        }
        v
    }
}

fn own() -> PathBuf {
    store::user_dir("DOCUMENTS")
        .unwrap_or_else(|| home().join("Documents"))
        .join("Notes")
}

/// Its vaults are taken over once, so that they stay when it is gone
fn obsidian() -> Vec<PathBuf> {
    let v: Value = std::fs::read_to_string(store::config_home().join("obsidian/obsidian.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    v["vaults"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|x| x.1["path"].as_str())
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .collect()
}

pub fn read(dir: &Path) -> Vec<Note> {
    let (mut v, mut todo) = (vec![], vec![dir.to_path_buf()]);
    'all: while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with('.') {
                continue;
            }
            let (p, Ok(t)) = (e.path(), e.file_type()) else {
                continue;
            };
            if t.is_dir() {
                todo.push(p)
            } else if let Some(s) = n.strip_suffix(".md")
                && let Ok(m) = std::fs::metadata(&p)
                && m.is_file()
                && m.len() < 2 << 20
                && let Ok(text) = std::fs::read_to_string(&p)
            {
                v.push(Note {
                    name: s.into(),
                    at: m.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    text,
                    path: p,
                })
            }
            if v.len() > 5000 {
                break 'all;
            }
        }
    }
    v.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.path.cmp(&b.path)));
    v
}

/// whole or not at all
pub fn write(p: &Path, t: &str) -> std::io::Result<SystemTime> {
    let real = std::fs::canonicalize(p).unwrap_or_else(|_| p.into());
    let tmp = real.with_file_name(format!(
        ".{}.{}.new",
        real.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    std::fs::write(&tmp, t)?;
    if let Ok(m) = std::fs::metadata(&real) {
        std::fs::set_permissions(&tmp, m.permissions()).ok();
    }
    std::fs::rename(&tmp, &real).inspect_err(|_| {
        std::fs::remove_file(&tmp).ok();
    })?;
    std::fs::metadata(&real)?.modified()
}

/// a name that every disk takes
pub fn tidy(n: &str) -> String {
    let s: String = n
        .chars()
        .map(|c| {
            if "/\\:*?\"<>|#^[]".contains(c) || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_start_matches('.')
        .chars()
        .take(100)
        .collect::<String>()
        .trim()
        .into()
}

/// Where a note called `name` belongs; `a/b` is in the folder a. Never outside of `dir`
pub fn place(dir: &Path, name: &str) -> Option<PathBuf> {
    let name = name.strip_suffix(".md").unwrap_or(name);
    let mut v: Vec<String> = name
        .split('/')
        .map(tidy)
        .filter(|x| !x.is_empty())
        .collect();
    let last = v.pop()?;
    let mut p = dir.to_path_buf();
    for x in v {
        p.push(x);
        // a link would lead away
        if p.is_symlink() {
            return None;
        }
    }
    Some(p.join(format!("{last}.md")))
}

/// a note that is not there yet; an old one is never touched
pub fn create(p: &Path, t: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?
    }
    std::fs::File::create_new(p)?.write_all(t.as_bytes())
}

/// how a note begins, without the signs of markdown
pub fn first(t: &str) -> String {
    t.lines()
        .map(|l| {
            let l = l.trim_start_matches(['#', '-', '*', '>', ' ']);
            ["[ ] ", "[x] ", "[X] "]
                .iter()
                .find_map(|b| l.strip_prefix(b))
                .unwrap_or(l)
                .replace("[[", "")
                .replace("]]", "")
                .trim()
                .to_string()
        })
        .find(|l| !l.is_empty())
        .unwrap_or("empty".into())
        .chars()
        .take(120)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    #[test]
    fn names() {
        assert_eq!(
            (tidy(" a/b: c? "), tidy("..x"), tidy("  ")),
            ("a b c".into(), "x".into(), String::new())
        );
        assert_eq!(first("\n# - [ ] milk\nx"), "milk");
        assert_eq!(first("[[Boat]] and [[Whales]]"), "Boat and Whales");
        assert_eq!(first("xylophone"), "xylophone");
        let d = Path::new("/v");
        assert_eq!(place(d, "a/b.md"), Some("/v/a/b.md".into()));
        assert_eq!(place(d, "../../etc/x"), Some("/v/etc/x.md".into()));
        assert_eq!((place(d, ".."), place(d, "")), (None, None));
    }
}
