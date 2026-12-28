//! what a folder holds: entries, their kinds, order
use std::cmp::Ordering;
use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Folder,
    Image,
    Vector,
    Video,
    Audio,
    Pdf,
    Doc,
    Sheet,
    Slides,
    Archive,
    Code,
    Text,
    Font,
    Disk,
    App,
    Config,
    Data,
    Model,
    Key,
    Torrent,
    Package,
    Unknown,
}

impl Kind {
    pub fn of(name: &str, mode: u32) -> Kind {
        let low = name.to_lowercase();
        let ext = low
            .rsplit_once('.')
            .filter(|(a, _)| !a.is_empty())
            .map(|(_, e)| e)
            .unwrap_or("");
        use Kind::*;
        match ext {
            "png" | "jpg" | "jpeg" | "jpe" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "avif"
            | "heic" | "heif" | "jxl" | "ico" | "hdr" | "qoi" | "tga" | "ppm" | "pgm" | "pbm"
            | "cr2" | "cr3" | "nef" | "arw" | "dng" | "raf" | "orf" | "xcf" | "psd" | "kra"
            | "exr" => Image,
            "svg" | "svgz" | "ai" | "eps" | "fig" | "sketch" => Vector,
            "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" | "wmv" | "flv" | "mpg" | "mpeg"
            | "3gp" | "ogv" | "mts" | "m2ts" | "vob" => Video,
            "mp3" | "flac" | "ogg" | "opus" | "wav" | "m4a" | "aac" | "wma" | "aiff" | "aif"
            | "ape" | "mid" | "midi" | "m4b" | "wv" => Audio,
            "pdf" | "djvu" | "ps" | "epub" | "fb2" | "mobi" | "cbz" | "cbr" => Pdf,
            "doc" | "docx" | "odt" | "rtf" | "pages" => Doc,
            "xls" | "xlsx" | "ods" | "csv" | "tsv" | "numbers" => Sheet,
            "ppt" | "pptx" | "odp" => Slides,
            "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "zst" | "bz2" | "tgz" | "txz" | "tbz"
            | "tbz2" | "tzst" | "lz4" | "lzma" | "cab" | "cpio" | "jar" | "war" => {
                if low.ends_with(".pkg.tar.zst") || low.ends_with(".pkg.tar.xz") {
                    Package
                } else {
                    Archive
                }
            }
            "deb" | "rpm" | "apk" | "aab" | "ipa" | "flatpak" | "snap" | "msi" | "dmg" | "pkg"
            | "crate" | "whl" | "gem" => Package,
            "iso" | "img" | "qcow2" | "vdi" | "vmdk" | "vhd" | "vhdx" | "wim" => Disk,
            "ttf" | "otf" | "woff" | "woff2" | "ttc" | "pfb" => Font,
            "exe" | "appimage" | "desktop" | "com" | "scr" => App,
            "torrent" | "magnet" => Torrent,
            "key" | "pem" | "crt" | "cer" | "p12" | "pfx" | "asc" | "gpg" | "pub" | "kdbx"
            | "csr" | "der" => Key,
            "stl" | "obj" | "fbx" | "gltf" | "glb" | "blend" | "step" | "stp" | "3mf" | "dae"
            | "ply" | "iges" | "scad" => Model,
            "db" | "sqlite" | "sqlite3" | "sql" | "parquet" | "mdb" | "dump" | "bak" => Data,
            "json" | "jsonc" | "json5" | "toml" | "yaml" | "yml" | "ini" | "conf" | "cfg"
            | "kdl" | "env" | "xml" | "plist" | "properties" | "lock" | "service" | "timer"
            | "socket" | "rules" | "editorconfig" | "nix" => Config,
            "rs" | "js" | "ts" | "tsx" | "jsx" | "mjs" | "cjs" | "py" | "go" | "c" | "h"
            | "cpp" | "cc" | "hpp" | "hh" | "cs" | "java" | "kt" | "kts" | "swift" | "rb"
            | "php" | "lua" | "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat" | "qml" | "html"
            | "htm" | "css" | "scss" | "sass" | "less" | "vue" | "svelte" | "astro" | "dart"
            | "ex" | "exs" | "erl" | "hs" | "ml" | "zig" | "nim" | "r" | "jl" | "pl" | "asm"
            | "s" | "frag" | "vert" | "glsl" | "wgsl" | "hlsl" | "cmake" | "gradle" | "patch"
            | "diff" | "ipynb" | "graphql" | "proto" | "vim" | "el" | "clj" => Code,
            "txt" | "md" | "markdown" | "rst" | "log" | "org" | "tex" | "srt" | "ass" | "vtt"
            | "nfo" | "adoc" => Text,
            _ => match low.as_str() {
                "makefile" | "dockerfile" | "containerfile" | "pkgbuild" | "justfile"
                | "cmakelists.txt" | "rakefile" | "gemfile" => Code,
                "readme" | "license" | "licence" | "copying" | "authors" | "changelog"
                | "notes" | "todo" => Text,
                ".gitignore" | ".gitattributes" | ".bashrc" | ".zshrc" | ".profile" | ".env"
                | ".npmrc" | ".editorconfig" | ".gitconfig" => Config,
                _ if mode & 0o111 != 0 && mode & libc::S_IFMT == libc::S_IFREG => App,
                _ => Unknown,
            },
        }
    }

    pub fn icon(self) -> &'static str {
        use Kind::*;
        match self {
            Folder => "folder",
            Image => "photo",
            Vector => "vector",
            Video => "movie",
            Audio => "music",
            Pdf => "file-type-pdf",
            Doc => "file-text",
            Sheet => "file-spreadsheet",
            Slides => "presentation",
            Archive => "archive",
            Code => "code",
            Text => "notes",
            Font => "letter-case",
            Disk => "disc",
            App => "app-window",
            Config => "adjustments-horizontal",
            Data => "database",
            Model => "cube",
            Key => "key",
            Torrent => "download",
            Package => "package",
            Unknown => "file",
        }
    }

    pub fn label(self) -> &'static str {
        use Kind::*;
        match self {
            Folder => "folder",
            Image => "picture",
            Vector => "vector picture",
            Video => "video",
            Audio => "audio",
            Pdf => "book or pdf",
            Doc => "document",
            Sheet => "table",
            Slides => "slides",
            Archive => "archive",
            Code => "code",
            Text => "text",
            Font => "font",
            Disk => "disk image",
            App => "program",
            Config => "settings",
            Data => "database",
            Model => "3d model",
            Key => "key",
            Torrent => "torrent",
            Package => "package",
            Unknown => "file",
        }
    }

    /// degrees of the colour circle, none for the neutral ones
    pub fn hue(self) -> Option<f32> {
        use Kind::*;
        Some(match self {
            Image | Vector => 158.,
            Video => 268.,
            Audio => 338.,
            Pdf => 6.,
            Doc => 214.,
            Sheet => 140.,
            Slides => 26.,
            Archive => 42.,
            Code => 196.,
            Font => 300.,
            Disk => 230.,
            App => 178.,
            Data => 250.,
            Model => 80.,
            Key => 48.,
            Torrent => 120.,
            Package => 30.,
            Folder | Text | Config | Unknown => return None,
        })
    }

    pub fn textual(self) -> bool {
        matches!(self, Kind::Code | Kind::Text | Kind::Config)
    }

    pub fn thumb(self) -> bool {
        matches!(
            self,
            Kind::Image | Kind::Vector | Kind::Video | Kind::Pdf | Kind::Audio | Kind::Font
        )
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub dir: bool,
    pub link: Option<PathBuf>,
    pub broken: bool,
    pub hidden: bool,
    pub size: u64,
    pub mtime: i64,
    pub btime: i64,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub kind: Kind,
    pub tags: Vec<String>,
    /// a line under the name: where it was found, where it was before the trash
    pub note: Option<String>,
    /// place before the trash
    pub origin: Option<PathBuf>,
}

pub type Item = Arc<Entry>;

fn read_tags(path: &Path) -> Vec<String> {
    let Ok(c) = CString::new(path.as_os_str().as_bytes()) else {
        return vec![];
    };
    let mut buf = [0u8; 512];
    // SAFETY: the name is a valid C string and the size of the buffer is passed along
    let n = unsafe {
        libc::getxattr(
            c.as_ptr(),
            c"user.xdg.tags".as_ptr(),
            buf.as_mut_ptr().cast(),
            buf.len(),
        )
    };
    if n <= 0 {
        return vec![];
    }
    String::from_utf8_lossy(&buf[..n as usize])
        .split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn write_tags(path: &Path, tags: &[String]) -> std::io::Result<()> {
    if tags.is_empty() {
        match xattr::remove(path, "user.xdg.tags") {
            Err(e) if e.raw_os_error() != Some(libc::ENODATA) => Err(e),
            _ => Ok(()),
        }
    } else {
        xattr::set(path, "user.xdg.tags", tags.join(",").as_bytes())
    }
}

impl Entry {
    pub fn read(path: &Path) -> Option<Entry> {
        let l = fs::symlink_metadata(path).ok()?;
        let (mut m, mut link, mut broken) = (l.clone(), None, false);
        if l.file_type().is_symlink() {
            link = fs::read_link(path).ok();
            match fs::metadata(path) {
                Ok(t) => m = t,
                Err(_) => broken = true,
            }
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "/".into());
        let dir = m.is_dir();
        Some(Entry {
            hidden: name.starts_with('.') && name.len() > 1,
            dir,
            link,
            broken,
            size: if dir { 0 } else { m.len() },
            mtime: m.mtime(),
            btime: m
                .created()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(m.mtime(), |d| d.as_secs() as i64),
            mode: m.mode(),
            uid: m.uid(),
            gid: m.gid(),
            kind: if dir {
                Kind::Folder
            } else {
                Kind::of(&name, m.mode())
            },
            tags: read_tags(path),
            note: None,
            origin: None,
            path: path.to_path_buf(),
            name,
        })
    }
}

pub fn list(dir: &Path) -> std::io::Result<Vec<Item>> {
    let mut v = Vec::new();
    // names that a .hidden file asks to hide
    let hide: Vec<String> = fs::read_to_string(dir.join(".hidden"))
        .map(|t| t.lines().map(|l| l.trim().to_string()).collect())
        .unwrap_or_default();
    for e in fs::read_dir(dir)? {
        let Ok(e) = e else { continue };
        if let Some(mut x) = Entry::read(&e.path()) {
            if hide.contains(&x.name) {
                x.hidden = true
            }
            v.push(Arc::new(x));
        }
    }
    Ok(v)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SortBy {
    #[default]
    Name,
    Size,
    Modified,
    Created,
    Type,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum GroupBy {
    #[default]
    None,
    Type,
    Date,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum View {
    #[default]
    Grid,
    List,
    Columns,
    Tree,
}

/// "file 2" before "file 10", letters without regard to their case
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(p), Some(q)) if p.is_ascii_digit() && q.is_ascii_digit() => {
                let num = |i: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = i.peek().filter(|c| c.is_ascii_digit()) {
                        s.push(*c);
                        i.next();
                    }
                    let t = s.trim_start_matches('0').to_string();
                    (t.len(), t)
                };
                let (m, n) = (num(&mut x), num(&mut y));
                if m != n {
                    return m.cmp(&n);
                }
            }
            (Some(p), Some(q)) => {
                let (l, r) = (
                    p.to_lowercase().next().unwrap_or(p),
                    q.to_lowercase().next().unwrap_or(q),
                );
                if l != r {
                    // signs before letters, as people expect of "_drafts"
                    return (l.is_alphanumeric(), l).cmp(&(r.is_alphanumeric(), r));
                }
                x.next();
                y.next();
            }
        }
    }
}

pub fn sort(v: &mut [Item], by: SortBy, desc: bool, dirs_first: bool) {
    v.sort_by(|a, b| {
        if dirs_first && a.dir != b.dir {
            return b.dir.cmp(&a.dir);
        }
        let o = match by {
            SortBy::Name => Ordering::Equal,
            SortBy::Size => a.size.cmp(&b.size),
            SortBy::Modified => a.mtime.cmp(&b.mtime),
            SortBy::Created => a.btime.cmp(&b.btime),
            SortBy::Type => a
                .kind
                .label()
                .cmp(b.kind.label())
                .then_with(|| ext(&a.name).cmp(&ext(&b.name))),
        };
        let o = if o == Ordering::Equal {
            let n = natural(&a.name, &b.name);
            if by != SortBy::Name {
                return n;
            }
            n
        } else {
            o
        };
        if desc { o.reverse() } else { o }
    });
}

pub fn ext(name: &str) -> String {
    name.rsplit_once('.')
        .filter(|(a, _)| !a.is_empty())
        .map(|(_, e)| e.to_lowercase())
        .unwrap_or_default()
}

/// "archive.tar.gz" → ("archive", ".tar.gz")
pub fn split_name(name: &str) -> (&str, &str) {
    let low = name.to_lowercase();
    for t in [".tar.gz", ".tar.xz", ".tar.zst", ".tar.bz2", ".pkg.tar.zst"] {
        if low.ends_with(t) && name.len() > t.len() {
            return name.split_at(name.len() - t.len());
        }
    }
    match name.rfind('.') {
        Some(i) if i > 0 && name.len() - i <= 12 && !name[i..].contains(' ') => name.split_at(i),
        _ => (name, ""),
    }
}

pub fn size_text(n: u64) -> String {
    let mut x = n as f64;
    for u in ["B", "KB", "MB", "GB", "TB"] {
        if x < 1000. || u == "TB" {
            return if u == "B" {
                format!("{n} B")
            } else if x < 10. {
                format!("{x:.1} {u}")
            } else {
                format!("{x:.0} {u}")
            };
        }
        x /= 1024.;
    }
    unreachable!()
}

pub fn date_text(t: i64) -> String {
    use jiff::{Timestamp, tz::TimeZone};
    let Ok(ts) = Timestamp::from_second(t) else {
        return String::new();
    };
    let z = ts.to_zoned_datetime(TimeZone::system());
    let now = jiff::ZonedDateTime::now();
    let days = now
        .date()
        .since(z.date())
        .map(|s| s.get_days())
        .unwrap_or(999);
    if days == 0 {
        z.strftime("today, %H:%M").to_string()
    } else if days == 1 {
        z.strftime("yesterday, %H:%M").to_string()
    } else if z.year() == now.year() {
        z.strftime("%-d %b, %H:%M").to_string().to_lowercase()
    } else {
        z.strftime("%-d %b %Y").to_string().to_lowercase()
    }
}

pub fn date_full(t: i64) -> String {
    use jiff::{Timestamp, tz::TimeZone};
    Timestamp::from_second(t)
        .map(|ts| {
            ts.to_zoned_datetime(TimeZone::system())
                .strftime("%-d %B %Y, %H:%M:%S")
                .to_string()
                .to_lowercase()
        })
        .unwrap_or_default()
}

pub fn date_group(t: i64) -> &'static str {
    let d = (jiff::Timestamp::now().as_second() - t) / 86400;
    match d {
        ..1 => "today",
        1 => "yesterday",
        2..=7 => "this week",
        8..=31 => "this month",
        32..=365 => "this year",
        _ => "older",
    }
}

pub fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| "/".into())
}

pub fn tilde(p: &Path) -> String {
    match p.strip_prefix(home()) {
        Ok(r) if r.as_os_str().is_empty() => "~".into(),
        Ok(r) => format!("~/{}", r.display()),
        _ => p.display().to_string(),
    }
}

pub fn expand(text: &str) -> PathBuf {
    let t = text.trim();
    let t = t
        .strip_prefix("file://")
        .map(|t| {
            percent_encoding::percent_decode_str(t)
                .decode_utf8_lossy()
                .into_owned()
        })
        .unwrap_or_else(|| t.to_string());
    if t == "~" {
        home()
    } else if let Some(r) = t.strip_prefix("~/") {
        home().join(r)
    } else {
        PathBuf::from(t)
    }
}

pub fn uri(p: &Path) -> String {
    const KEEP: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
        .remove(b'/')
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'~')
        .remove(b'!')
        .remove(b'$')
        .remove(b'&')
        .remove(b'\'')
        .remove(b'(')
        .remove(b')')
        .remove(b'*')
        .remove(b'+')
        .remove(b',')
        .remove(b';')
        .remove(b'=')
        .remove(b':')
        .remove(b'@');
    format!(
        "file://{}",
        percent_encoding::percent_encode(p.as_os_str().as_bytes(), KEEP)
    )
}

pub fn from_uri(u: &str) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let r = u.trim().strip_prefix("file://")?;
    let r = &r[r.find('/')?..];
    Some(std::ffi::OsString::from_vec(percent_encoding::percent_decode_str(r).collect()).into())
}

/// everything below a folder: bytes, files, folders
pub fn weigh(
    p: &Path,
    stop: &std::sync::atomic::AtomicBool,
    step: &mut dyn FnMut(u64, u64, u64),
) -> (u64, u64, u64) {
    let (mut b, mut f, mut d) = (0, 0, 0);
    let mut todo = vec![p.to_path_buf()];
    let mut n = 0u32;
    while let Some(p) = todo.pop() {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
        let Ok(m) = fs::symlink_metadata(&p) else {
            continue;
        };
        if m.is_dir() {
            d += 1;
            if let Ok(r) = fs::read_dir(&p) {
                todo.extend(r.flatten().map(|e| e.path()))
            }
        } else {
            f += 1;
            b += m.len();
        }
        n += 1;
        if n % 4096 == 0 {
            step(b, f, d)
        }
    }
    (b, f, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn order() {
        let mut v = vec![
            "file 10",
            "file 2",
            "File 1",
            "b",
            "_a",
            "файл 3",
            "файл 12",
            "a",
        ];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(
            v,
            [
                "_a",
                "a",
                "b",
                "File 1",
                "file 2",
                "file 10",
                "файл 3",
                "файл 12"
            ]
        );
    }
    #[test]
    fn names() {
        assert_eq!(split_name("a.tar.gz"), ("a", ".tar.gz"));
        assert_eq!(split_name(".bashrc"), (".bashrc", ""));
        assert_eq!(split_name("v1. final thing"), ("v1. final thing", ""));
        assert_eq!(split_name("x.png"), ("x", ".png"));
    }
    #[test]
    fn uris() {
        let p = Path::new("/tmp/a b#%я.txt");
        assert_eq!(from_uri(&uri(p)).unwrap(), p);
        assert_eq!(from_uri("file://host/tmp/x").unwrap(), Path::new("/tmp/x"));
    }
    #[test]
    fn sizes() {
        assert_eq!(size_text(999), "999 B");
        assert_eq!(size_text(1536), "1.5 KB");
        assert_eq!(size_text(1 << 30), "1.0 GB");
    }
}
