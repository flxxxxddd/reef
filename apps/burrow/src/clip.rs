//! files in the clipboard, the way other file managers understand them
use std::io::Read;
use std::path::PathBuf;
use std::process::Command;

use wl_clipboard_rs::{copy, paste};

use crate::model::{from_uri, uri};

pub fn put(files: &[PathBuf], cut: bool) -> Result<(), String> {
    let uris: Vec<String> = files.iter().map(|f| uri(f)).collect();
    let src = |t: &str, mime: &str| copy::MimeSource {
        source: copy::Source::Bytes(t.as_bytes().into()),
        mime_type: copy::MimeType::Specific(mime.into()),
    };
    let verb = if cut { "cut" } else { "copy" };
    let mut v = vec![
        src(&(uris.join("\r\n") + "\r\n"), "text/uri-list"),
        src(
            &format!("{verb}\n{}", uris.join("\n")),
            "x-special/gnome-copied-files",
        ),
        src(
            &files
                .iter()
                .map(|f| f.display().to_string())
                .collect::<Vec<_>>()
                .join("\n"),
            "text/plain;charset=utf-8",
        ),
        src(
            &files
                .iter()
                .map(|f| f.display().to_string())
                .collect::<Vec<_>>()
                .join("\n"),
            "text/plain",
        ),
    ];
    if cut {
        v.push(src("1", "application/x-kde-cutselection"))
    }
    let mut o = copy::Options::new();
    o.omit_additional_text_mime_types(true);
    o.copy_multi(v).map_err(|e| e.to_string())
}

fn get(mime: &str) -> Option<Vec<u8>> {
    let (mut p, _) = paste::get_contents(
        paste::ClipboardType::Regular,
        paste::Seat::Unspecified,
        paste::MimeType::Specific(mime),
    )
    .ok()?;
    let mut v = vec![];
    p.read_to_end(&mut v).ok()?;
    Some(v)
}

pub enum Held {
    Files(Vec<PathBuf>, bool),
    Image(&'static str, Vec<u8>),
    Text(String),
    Nothing,
}

pub fn types() -> Vec<String> {
    paste::get_mime_types(paste::ClipboardType::Regular, paste::Seat::Unspecified)
        .map(|s| s.into_iter().collect())
        .unwrap_or_default()
}

pub fn read() -> Held {
    let t = types();
    let has = |m: &str| t.iter().any(|x| x == m);
    if has("text/uri-list")
        && let Some(v) = get("text/uri-list")
    {
        let f: Vec<PathBuf> = String::from_utf8_lossy(&v)
            .lines()
            .filter_map(from_uri)
            .collect();
        if !f.is_empty() {
            let cut = has("application/x-kde-cutselection")
                && get("application/x-kde-cutselection").is_some_and(|v| v.starts_with(b"1"))
                || has("x-special/gnome-copied-files")
                    && get("x-special/gnome-copied-files").is_some_and(|v| v.starts_with(b"cut"));
            return Held::Files(f, cut);
        }
    }
    if has("x-special/gnome-copied-files")
        && let Some(v) = get("x-special/gnome-copied-files")
    {
        let s = String::from_utf8_lossy(&v).into_owned();
        let f: Vec<PathBuf> = s.lines().filter_map(from_uri).collect();
        if !f.is_empty() {
            return Held::Files(f, s.starts_with("cut"));
        }
    }
    for (m, e) in [
        ("image/png", "png"),
        ("image/jpeg", "jpg"),
        ("image/webp", "webp"),
        ("image/gif", "gif"),
        ("image/svg+xml", "svg"),
    ] {
        if has(m)
            && let Some(v) = get(m)
            && !v.is_empty()
        {
            return Held::Image(e, v);
        }
    }
    for m in ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"] {
        if has(m)
            && let Some(v) = get(m)
            && !v.is_empty()
        {
            return Held::Text(String::from_utf8_lossy(&v).into_owned());
        }
    }
    Held::Nothing
}

pub fn clear() {
    copy::clear(copy::ClipboardType::Regular, copy::Seat::All).ok();
}

pub fn text(t: &str) {
    // through the tool of the system: it outlives us
    use std::io::Write;
    if let Ok(mut p) = Command::new("wl-copy")
        .stdin(std::process::Stdio::piped())
        .spawn()
    {
        if let Some(mut i) = p.stdin.take() {
            i.write_all(t.as_bytes()).ok();
        }
        std::thread::spawn(move || p.wait());
    }
}
