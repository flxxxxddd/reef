//! the trash of freedesktop, and names that nobody has yet
use std::ffi::CString;
use std::fs;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use crate::model::{home, split_name};

pub fn rename_new(a: &Path, b: &Path) -> io::Result<()> {
    let (x, y) = (
        CString::new(a.as_os_str().as_bytes())?,
        CString::new(b.as_os_str().as_bytes())?,
    );
    // SAFETY: two valid C strings
    if unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            x.as_ptr(),
            libc::AT_FDCWD,
            y.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    } == 0
    {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    // some disks (network, fuse) don't know the flag
    if matches!(e.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS)) {
        if fs::symlink_metadata(b).is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        return fs::rename(a, b);
    }
    Err(e)
}

/// "name.png" → "name (2).png" while it is taken
pub fn free(p: &Path) -> PathBuf {
    if fs::symlink_metadata(p).is_err() {
        return p.into();
    }
    let n = p
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let (mut stem, ext) = if p.is_dir() {
        (n.as_str(), "")
    } else {
        split_name(&n)
    };
    let mut i = 2;
    if let Some(k) = stem.rfind(" (")
        && let Some(d) = stem[k + 2..].strip_suffix(')')
        && let Ok(v) = d.parse::<u32>()
    {
        i = v + 1;
        stem = &stem[..k];
    }
    loop {
        let c = p.with_file_name(format!("{stem} ({i}){ext}"));
        if fs::symlink_metadata(&c).is_err() {
            return c;
        }
        i += 1;
    }
}

fn uid() -> u32 {
    unsafe { libc::getuid() }
}

pub fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/share"))
}

pub fn home_trash() -> PathBuf {
    data_home().join("Trash")
}

pub fn mounts() -> Vec<(PathBuf, String, String)> {
    let un = |s: &str| {
        s.replace("\\040", " ")
            .replace("\\011", "\t")
            .replace("\\134", "\\")
    };
    fs::read_to_string("/proc/self/mounts")
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let mut i = l.split(' ');
            let (d, m, t) = (i.next()?, i.next()?, i.next()?);
            Some((PathBuf::from(un(m)), un(d), t.to_string()))
        })
        .collect()
}

fn topdir(p: &Path) -> PathBuf {
    mounts()
        .into_iter()
        .map(|m| m.0)
        .filter(|m| p.starts_with(m))
        .max_by_key(|m| m.components().count())
        .unwrap_or_else(|| "/".into())
}

pub fn trash_dirs() -> Vec<PathBuf> {
    let mut v = vec![home_trash()];
    // the tests keep to a trash of their own
    if std::env::var_os("REEF_ONE_TRASH").is_some() {
        return v;
    }
    let u = uid();
    for (m, dev, t) in mounts() {
        if !(dev.starts_with('/') || t == "tmpfs" || t.starts_with("fuse"))
            || m.starts_with("/proc")
            || m.starts_with("/sys")
            || t == "fuse.portal"
            || t.contains("gvfs")
        {
            continue;
        }
        for d in [m.join(format!(".Trash/{u}")), m.join(format!(".Trash-{u}"))] {
            if d.join("files").is_dir() && !v.contains(&d) {
                v.push(d)
            }
        }
    }
    v
}

fn into_trash(dir: &Path, p: &Path, told: &Path) -> io::Result<PathBuf> {
    for d in ["files", "info"] {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir.join(d))?
    }
    let name = p
        .file_name()
        .ok_or_else(|| io::Error::other("this can't go to the trash"))?
        .to_string_lossy()
        .into_owned();
    let (stem, ext) = split_name(&name);
    let when = jiff::ZonedDateTime::now()
        .strftime("%Y-%m-%dT%H:%M:%S")
        .to_string();
    let path = &crate::model::uri(told)["file://".len()..];
    for i in 1..100_000u32 {
        let n = if i == 1 {
            name.clone()
        } else {
            format!("{stem}.{i}{ext}")
        };
        let info = dir.join("info").join(format!("{n}.trashinfo"));
        let mut f = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&info)
        {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        writeln!(f, "[Trash Info]\nPath={path}\nDeletionDate={when}")?;
        let to = dir.join("files").join(&n);
        match rename_new(p, &to) {
            Ok(()) => return Ok(to),
            Err(e) => {
                fs::remove_file(&info).ok();
                if e.kind() != io::ErrorKind::AlreadyExists {
                    return Err(e);
                }
            }
        }
    }
    Err(io::Error::other("the trash is full of this name"))
}

pub fn trash(p: &Path) -> io::Result<PathBuf> {
    let p = &std::path::absolute(p)?;
    match into_trash(&home_trash(), p, p) {
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {}
        r => return r,
    }
    let top = topdir(p);
    if p == &top {
        return Err(io::Error::other("this is a whole disk"));
    }
    let rel = p.strip_prefix(&top).unwrap_or(p);
    let shared = top.join(".Trash");
    let sticky = fs::symlink_metadata(&shared).is_ok_and(|m| m.is_dir() && m.mode() & 0o1000 != 0);
    let dir = if sticky {
        shared.join(uid().to_string())
    } else {
        top.join(format!(".Trash-{}", uid()))
    };
    into_trash(&dir, p, rel).map_err(|e| {
        if e.raw_os_error() == Some(libc::EXDEV) {
            io::Error::other("no trash on this disk, only deleting for good works")
        } else {
            e
        }
    })
}

pub fn info_of(f: &Path) -> Option<PathBuf> {
    let files = f.parent()?;
    if files.file_name()? != "files" {
        return None;
    }
    let i = files
        .parent()?
        .join("info")
        .join(format!("{}.trashinfo", f.file_name()?.to_string_lossy()));
    i.is_file().then_some(i)
}

/// what is in the trash: the file, its old place, when it came
pub fn trashed() -> Vec<(PathBuf, PathBuf, i64)> {
    let mut v = vec![];
    for d in trash_dirs() {
        let top = topdir(&d);
        for e in fs::read_dir(d.join("files"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let f = e.path();
            let (mut was, mut when) = (f.clone(), 0);
            if let Some(t) = info_of(&f).and_then(|i| fs::read_to_string(i).ok()) {
                for l in t.lines() {
                    if let Some(p) = l.strip_prefix("Path=") {
                        let p = crate::model::from_uri(&format!("file:///{p}")).unwrap_or_default();
                        let p = p.to_string_lossy().trim_start_matches('/').to_string();
                        was = if l.starts_with("Path=/") {
                            Path::new("/").join(p)
                        } else {
                            top.join(p)
                        };
                    }
                    if let Some(t) = l.strip_prefix("DeletionDate=") {
                        when = t
                            .trim()
                            .parse::<jiff::civil::DateTime>()
                            .ok()
                            .and_then(|d| d.to_zoned_datetime(jiff::tz::TimeZone::system()).ok())
                            .map(|z| z.timestamp().as_second())
                            .unwrap_or(0);
                    }
                }
            }
            v.push((f, was, when));
        }
    }
    v
}

/// out of the trash again; what stands in its old place now stays there
pub fn put_back(f: &Path, was: &Path) -> io::Result<()> {
    let info = info_of(f);
    rename_new(f, was)?;
    if let Some(i) = info {
        fs::remove_file(i).ok();
    }
    Ok(())
}
