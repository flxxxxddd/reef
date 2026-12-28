//! what is inside of an archive, shown as folders
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::model::{Entry, Item, Kind};
use crate::ops::tarred;

#[derive(Clone, Debug)]
pub struct Member {
    pub path: String,
    pub dir: bool,
    pub size: u64,
    pub mtime: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    Password,
    Broken(String),
}

pub fn members(a: &Path, pw: Option<&str>) -> Result<Vec<Member>, Trouble> {
    if tarred(a) {
        return tar(a);
    }
    use std::io::Write;
    use std::os::unix::process::CommandExt;
    let mut c = Command::new("7z");
    c.args(["l", "-slt", "-ba", "--"])
        .arg(a)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // SAFETY: only setsid runs between fork and exec; without a terminal it asks on stdin
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        })
    };
    let mut p = c.spawn().map_err(|e| Trouble::Broken(e.to_string()))?;
    if let Some(mut i) = p.stdin.take() {
        writeln!(i, "{}", pw.unwrap_or("")).ok();
    }
    let o = p
        .wait_with_output()
        .map_err(|e| Trouble::Broken(e.to_string()))?;
    let t = String::from_utf8_lossy(&o.stdout);
    if !o.status.success() {
        let e = format!("{t}{}", String::from_utf8_lossy(&o.stderr));
        let low = e.to_lowercase();
        return Err(if low.contains("password") || low.contains("encrypted") {
            Trouble::Password
        } else {
            Trouble::Broken("the archive can't be read".into())
        });
    }
    let mut v = vec![];
    for block in t.split("\n\n") {
        let mut m = Member {
            path: String::new(),
            dir: false,
            size: 0,
            mtime: 0,
        };
        for l in block.lines() {
            let Some((k, x)) = l.split_once(" = ") else {
                continue;
            };
            match k {
                "Path" => m.path = x.trim_end_matches('/').into(),
                "Folder" => m.dir |= x == "+",
                "Attributes" => {
                    m.dir |= x.starts_with('D')
                        || x.split(' ').any(|p| p.len() == 10 && p.starts_with('d'))
                }
                "Size" => m.size = x.parse().unwrap_or(0),
                "Modified" => m.mtime = when(x),
                _ => {}
            }
        }
        if !m.path.is_empty() {
            v.push(m)
        }
    }
    Ok(v)
}

fn when(x: &str) -> i64 {
    x.get(..19)
        .and_then(|t| t.replace(' ', "T").parse::<jiff::civil::DateTime>().ok())
        .and_then(|d| d.to_zoned_datetime(jiff::tz::TimeZone::system()).ok())
        .map(|z| z.timestamp().as_second())
        .unwrap_or(0)
}

fn tar(a: &Path) -> Result<Vec<Member>, Trouble> {
    // mtree is the one listing of it that a program can read without guessing
    let o = Command::new("bsdtar")
        .args([
            "-cf",
            "-",
            "--format=mtree",
            "--options=!all,type,size,time",
        ])
        .arg(format!("@{}", a.display()))
        .output()
        .map_err(|e| Trouble::Broken(e.to_string()))?;
    if !o.status.success() {
        return Err(Trouble::Broken("the archive can't be read".into()));
    }
    let mut v = vec![];
    for l in String::from_utf8_lossy(&o.stdout).lines() {
        if l.starts_with('#') || l.starts_with('/') {
            continue;
        }
        let mut i = l.split(' ');
        let Some(p) = i.next() else { continue };
        let p = octal(p);
        let p = p.trim_start_matches("./").trim_end_matches('/').to_string();
        if p.is_empty() || p == "." {
            continue;
        }
        let mut m = Member {
            path: p,
            dir: false,
            size: 0,
            mtime: 0,
        };
        for w in i {
            if w == "type=dir" {
                m.dir = true
            }
            if let Some(s) = w.strip_prefix("size=") {
                m.size = s.parse().unwrap_or(0)
            }
            if let Some(s) = w.strip_prefix("time=") {
                m.mtime = s
                    .split('.')
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0)
            }
        }
        v.push(m);
    }
    Ok(v)
}

fn octal(p: &str) -> String {
    let b = p.as_bytes();
    let (mut v, mut i) = (vec![], 0);
    while i < b.len() {
        if b[i] == b'\\'
            && i + 3 < b.len()
            && let Ok(n) = u8::from_str_radix(&p[i + 1..i + 4], 8)
        {
            v.push(n);
            i += 4
        } else {
            v.push(b[i]);
            i += 1
        }
    }
    String::from_utf8_lossy(&v).into_owned()
}

/// one folder of it; `path` of an entry is the archive with the place inside added
pub fn folder(a: &Path, all: &[Member], inner: &str) -> Vec<Item> {
    let pre = if inner.is_empty() {
        String::new()
    } else {
        format!("{inner}/")
    };
    let mut v: BTreeMap<String, Entry> = BTreeMap::new();
    for m in all {
        let Some(r) = m.path.strip_prefix(&pre) else {
            continue;
        };
        if r.is_empty() {
            continue;
        }
        let (name, deep) = match r.split_once('/') {
            Some((n, _)) => (n, true),
            None => (r, false),
        };
        let dir = deep || m.dir;
        let e = v.entry(name.to_string()).or_insert_with(|| Entry {
            path: a.join(&pre).join(name),
            name: name.into(),
            dir,
            link: None,
            broken: false,
            hidden: name.starts_with('.'),
            size: 0,
            mtime: 0,
            btime: 0,
            mode: 0o644,
            uid: 0,
            gid: 0,
            kind: if dir { Kind::Folder } else { Kind::of(name, 0) },
            tags: vec![],
            note: None,
            origin: None,
        });
        if !deep {
            e.mtime = m.mtime;
            e.size = if dir { 0 } else { m.size }
        } else if e.mtime == 0 {
            e.mtime = m.mtime
        }
    }
    v.into_values().map(Item::new).collect()
}

/// what is walked through like a folder
pub fn browses(p: &Path) -> bool {
    let n = p.to_string_lossy().to_lowercase();
    [
        ".zip", ".7z", ".rar", ".jar", ".iso", ".cab", ".deb", ".rpm",
    ]
    .iter()
    .any(|x| n.ends_with(x))
        || crate::ops::tarred(p)
}

pub fn opens(p: &Path) -> bool {
    let n = p
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    tarred(p)
        || [
            ".zip", ".7z", ".rar", ".jar", ".iso", ".cab", ".deb", ".rpm", ".apk", ".cbz", ".cbr",
            ".whl", ".war", ".xpi", ".epub", ".docx", ".xlsx", ".pptx", ".odt",
        ]
        .iter()
        .any(|e| n.ends_with(e))
        || [".gz", ".xz", ".zst", ".bz2"]
            .iter()
            .any(|e| n.ends_with(e))
}

/// cache for files opened right from an archive
pub fn shelf() -> PathBuf {
    let d = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("reef-burrow-open");
    std::fs::create_dir_all(&d).ok();
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inside() {
        let d = coral::testing::tree("archives");
        std::fs::create_dir_all(d.join("x/нет пробела")).unwrap();
        std::fs::write(d.join("x/нет пробела/файл 1.txt"), "12345").unwrap();
        std::fs::write(d.join("x/b.png"), "1").unwrap();
        for (n, c) in [
            ("a.zip", vec!["7z", "a", "-bso0"]),
            ("a.7z", vec!["7z", "a", "-bso0"]),
            ("a.tar.zst", vec!["bsdtar", "--zstd", "-cf"]),
        ] {
            assert!(
                Command::new(c[0])
                    .current_dir(&d)
                    .args(&c[1..])
                    .arg(n)
                    .arg("x")
                    .status()
                    .unwrap()
                    .success()
            );
            let m = members(&d.join(n), None).unwrap();
            let top = folder(&d.join(n), &m, "");
            assert_eq!(
                (top.len(), top[0].name.as_str(), top[0].dir),
                (1, "x", true),
                "{n} {m:?}"
            );
            let k = folder(&d.join(n), &m, "x");
            assert_eq!(
                k.iter()
                    .map(|e| (e.name.as_str(), e.dir))
                    .collect::<Vec<_>>(),
                [("b.png", false), ("нет пробела", true)],
                "{n}"
            );
            let f = folder(&d.join(n), &m, "x/нет пробела");
            assert_eq!((f[0].name.as_str(), f[0].size), ("файл 1.txt", 5), "{n}");
            assert!(f[0].mtime > 1_700_000_000, "{n}");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
