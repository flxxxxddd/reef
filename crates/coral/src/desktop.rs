//! the other programs of the desktop: a file manager, a terminal, something that plays a sound. Which ones are there differs
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::model::uri;
use crate::win::{start, told_by};

/// where a program is, when it is installed
pub fn which(n: &str) -> Option<PathBuf> {
    if n.contains('/') {
        return Path::new(n).is_file().then(|| n.into());
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(n))
        .find(|p| p.is_file())
}

/// a program of ours: the one that was built or installed beside this one comes first
pub fn sibling(n: &str) -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| Some(p.parent()?.join(n)))
        .filter(|p| p.is_file())
        .or_else(|| which(n))
}

/// shows a folder, or a file chosen in its folder: in Burrow, else in the file manager that answers on the bus
pub fn show(p: &Path) -> Result<(), String> {
    let (path, dir) = (p.display().to_string(), p.is_dir());
    if let Some(b) = sibling("reef-burrow") {
        return start(
            &b.display().to_string(),
            &if dir {
                vec![path.as_str()]
            } else {
                vec!["--select", path.as_str()]
            },
        );
    }
    let call = if dir { "ShowFolders" } else { "ShowItems" };
    let there = told_by(
        "busctl",
        &[
            "--user",
            "--timeout=5",
            "call",
            "org.freedesktop.FileManager1",
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1",
            call,
            "ass",
            "1",
            &uri(p),
            "",
        ],
        "",
    );
    if there.is_ok() {
        return Ok(());
    }
    start(
        "xdg-open",
        &[&(if dir { p } else { p.parent().unwrap_or(p) })
            .display()
            .to_string()],
    )
}

/// brings the window of a program of ours to the front, where the desktop lets others say so; elsewhere it stays where it is
pub fn front(app: &str) {
    let v: serde_json::Value = told_by("niri", &["msg", "--json", "windows"], "")
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let id = crate::app::id(app);
    if let Some(n) = v
        .as_array()
        .and_then(|v| v.iter().find(|w| w["app_id"] == id.as_str()))
        .and_then(|w| w["id"].as_u64())
    {
        told_by(
            "niri",
            &["msg", "action", "focus-window", "--id", &n.to_string()],
            "",
        )
        .ok();
    }
}

pub const TERMINALS: [&str; 8] = [
    "ghostty",
    "kitty",
    "foot",
    "alacritty",
    "wezterm",
    "konsole",
    "gnome-terminal",
    "xterm",
];

/// the terminal of this desktop: `$TERMINAL`, else the first one that is installed
pub fn terminal() -> String {
    std::env::var("TERMINAL")
        .ok()
        .filter(|t| which(t).is_some())
        .unwrap_or_else(|| {
            TERMINALS
                .into_iter()
                .find(|t| which(t).is_some())
                .unwrap_or("xterm")
                .into()
        })
}

/// a command in a terminal of its own
pub fn in_terminal(args: &[&str]) -> Result<(), String> {
    let t = terminal();
    let mut a = vec![match t.rsplit('/').next() {
        Some("gnome-terminal") => "--",
        _ => "-e",
    }];
    a.extend(args);
    start(&t, &a)
}

/// a sound file, by pipewire or by pulseaudio; returns when it is over
pub fn sound(p: &str, loud: f32) {
    let run = |prog: &str, volume: String| {
        Command::new(prog)
            .args([format!("--volume={volume}"), p.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
    };
    if !run("pw-play", format!("{loud:.2}")) {
        run("paplay", format!("{:.0}", loud * 65536.));
    }
}

/// whether `theme wallpaper FILE` is here: the dotfiles recolour the whole desktop with it, other desktops have no such thing
pub fn wallpaper() -> bool {
    crate::store::state_home().join("rice").is_dir() && which("theme").is_some()
}
