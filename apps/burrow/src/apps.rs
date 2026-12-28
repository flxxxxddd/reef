//! types of files and the programs that open them
use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use crate::model::{home, uri};
use crate::ops::data_home;
use crate::settings::config_home;

#[derive(Clone, Debug)]
pub struct App {
    pub id: String,
    pub name: String,
    pub exec: String,
    pub icon: Option<PathBuf>,
    pub mimes: Vec<String>,
    pub shown: bool,
    pub terminal: bool,
    pub file: PathBuf,
}

pub fn data_dirs() -> Vec<PathBuf> {
    let mut v = vec![data_home()];
    let d = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    v.extend(d.split(':').map(PathBuf::from));
    let mut seen = HashSet::new();
    v.retain(|p| seen.insert(p.clone()));
    v
}

struct Globs {
    ext: HashMap<String, (u32, String)>,
    name: HashMap<String, String>,
    parent: HashMap<String, Vec<String>>,
}

fn globs() -> &'static Globs {
    static G: OnceLock<Globs> = OnceLock::new();
    G.get_or_init(|| {
        let mut g = Globs {
            ext: HashMap::new(),
            name: HashMap::new(),
            parent: HashMap::new(),
        };
        for d in data_dirs() {
            for l in fs::read_to_string(d.join("mime/globs2"))
                .unwrap_or_default()
                .lines()
            {
                let mut i = l.splitn(3, ':');
                let (Some(w), Some(m), Some(p)) = (
                    i.next().and_then(|w| w.parse::<u32>().ok()),
                    i.next(),
                    i.next(),
                ) else {
                    continue;
                };
                let p = p.strip_suffix(":cs").unwrap_or(p).to_lowercase();
                if let Some(e) = p.strip_prefix("*.") {
                    if !e.contains(['*', '[', '?']) {
                        let k = g.ext.entry(e.to_string()).or_insert((0, String::new()));
                        if w > k.0 {
                            *k = (w, m.to_string())
                        }
                    }
                } else if !p.contains(['*', '[', '?']) {
                    g.name.entry(p).or_insert(m.to_string());
                }
            }
            for l in fs::read_to_string(d.join("mime/subclasses"))
                .unwrap_or_default()
                .lines()
            {
                if let Some((a, b)) = l.split_once(' ') {
                    g.parent.entry(a.into()).or_default().push(b.into())
                }
            }
        }
        g
    })
}

pub fn mime_by_name(name: &str) -> Option<String> {
    let g = globs();
    let low = name.to_lowercase();
    if let Some(m) = g.name.get(&low) {
        return Some(m.clone());
    }
    let mut at = 0;
    // the longest ending wins: tar.gz before gz
    while let Some(i) = low[at..].find('.') {
        at += i + 1;
        if let Some((_, m)) = g.ext.get(&low[at..]) {
            return Some(m.clone());
        }
    }
    None
}

pub fn mime_of(p: &Path) -> String {
    if p.is_dir() {
        return "inode/directory".into();
    }
    if let Some(m) = mime_by_name(&p.file_name().unwrap_or_default().to_string_lossy()) {
        return m;
    }
    Command::new("file")
        .args(["-Lb", "--mime-type", "--"])
        .arg(p)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|m| m.contains('/'))
        .unwrap_or_else(|| "application/octet-stream".into())
}

fn line(mime: &str) -> Vec<String> {
    let g = globs();
    let mut v = vec![mime.to_string()];
    let mut i = 0;
    while i < v.len() {
        for p in g.parent.get(&v[i]).into_iter().flatten() {
            if !v.contains(p) {
                v.push(p.clone())
            }
        }
        i += 1;
    }
    if mime.starts_with("text/") && !v.iter().any(|m| m == "text/plain") {
        v.push("text/plain".into())
    }
    v
}

fn parse(file: &Path, id: String) -> Option<App> {
    let t = fs::read_to_string(file).ok()?;
    let mut k: HashMap<&str, &str> = HashMap::new();
    let mut on = false;
    for l in t.lines() {
        if l.starts_with('[') {
            on = l.trim() == "[Desktop Entry]";
            continue;
        }
        if on && let Some((a, b)) = l.split_once('=') {
            k.entry(a.trim()).or_insert(b.trim());
        }
    }
    if k.get("Type").is_some_and(|t| *t != "Application") || k.get("Hidden") == Some(&"true") {
        return None;
    }
    let exec = k.get("Exec")?.to_string();
    if let Some(t) = k.get("TryExec")
        && which(t).is_none()
    {
        return None;
    }
    Some(App {
        name: k.get("Name").unwrap_or(&"").to_string(),
        icon: k.get("Icon").and_then(|i| icon(i)),
        mimes: k
            .get("MimeType")
            .map(|m| {
                m.split(';')
                    .filter(|m| !m.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        shown: k.get("NoDisplay") != Some(&"true"),
        terminal: k.get("Terminal") == Some(&"true"),
        file: file.to_path_buf(),
        id,
        exec,
    })
}

pub use coral::desktop::which;

/// the icons of `shell-icons`, a helper of the dotfiles, when it is there: it says in a file which program has which, and changes them with the wallpaper
fn painted(name: &str) -> Option<PathBuf> {
    type Icons = (SystemTime, PathBuf, HashMap<String, String>);
    static I: Mutex<Option<Icons>> = Mutex::new(None);
    let home = crate::settings::state_home().join("shell-icons");
    let read = |n: &str| {
        fs::read_to_string(home.join(n))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
    };
    let when = ["index.json", "settings.json"]
        .iter()
        .filter_map(|n| fs::metadata(home.join(n)).and_then(|m| m.modified()).ok())
        .max()?;
    let mut i = I.lock().unwrap();
    if i.as_ref().is_none_or(|i| i.0 != when) {
        let (s, x) = (read("settings.json")?, read("index.json")?);
        let icons = if s["on"] == true {
            x["icons"]
                .as_object()
                .map(|o| {
                    o.iter()
                        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            HashMap::new()
        };
        *i = Some((
            when,
            PathBuf::from(x["dir"].as_str().unwrap_or_default()),
            icons,
        ));
    }
    let (_, dir, icons) = i.as_ref()?;
    Some(
        dir.join("128x128/apps")
            .join(format!("{}.png", icons.get(name)?)),
    )
    .filter(|p| p.is_file())
}

/// a picture of an icon name in the theme of the system
pub fn icon(name: &str) -> Option<PathBuf> {
    if let Some(p) = painted(name) {
        return Some(p);
    }
    if name.starts_with('/') {
        return Some(PathBuf::from(name)).filter(|p| p.is_file());
    }
    static T: OnceLock<Vec<PathBuf>> = OnceLock::new();
    let roots = T.get_or_init(|| {
        let ini =
            fs::read_to_string(config_home().join("gtk-3.0/settings.ini")).unwrap_or_default();
        let first = ini
            .lines()
            .find_map(|l| l.strip_prefix("gtk-icon-theme-name="))
            .unwrap_or("Papirus-Dark")
            .trim()
            .to_string();
        let mut names = vec![first];
        let mut i = 0;
        let bases: Vec<PathBuf> = data_dirs()
            .iter()
            .map(|d| d.join("icons"))
            .chain([home().join(".icons")])
            .collect();
        let mut v = vec![];
        while i < names.len() && names.len() < 12 {
            for b in &bases {
                let d = b.join(&names[i]);
                if !d.is_dir() {
                    continue;
                }
                let t = fs::read_to_string(d.join("index.theme")).unwrap_or_default();
                for n in t
                    .lines()
                    .find_map(|l| l.strip_prefix("Inherits="))
                    .unwrap_or("")
                    .split(',')
                {
                    if !n.trim().is_empty() && !names.contains(&n.trim().to_string()) {
                        names.push(n.trim().into())
                    }
                }
                v.push(d);
            }
            i += 1;
        }
        for b in &bases {
            let d = b.join("hicolor");
            if d.is_dir() && !v.contains(&d) {
                v.push(d)
            }
        }
        v
    });
    for r in roots {
        for s in [
            "64x64/apps",
            "scalable/apps",
            "128x128/apps",
            "96x96/apps",
            "48x48/apps",
            "256x256/apps",
            "512x512/apps",
            "32x32/apps",
        ] {
            for e in ["svg", "png"] {
                let p = r.join(s).join(format!("{name}.{e}"));
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    ["svg", "png"]
        .iter()
        .map(|e| PathBuf::from(format!("/usr/share/pixmaps/{name}.{e}")))
        .find(|p| p.is_file())
}

fn changed(p: &Path) -> Option<SystemTime> {
    fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// the programs of some folders, and the times those folders had when they were read
struct Programs {
    list: Arc<Vec<App>>,
    times: Vec<(PathBuf, Option<SystemTime>)>,
}

impl Programs {
    fn read(dirs: &[PathBuf]) -> Self {
        let (mut seen, mut v, mut times) = (HashSet::new(), vec![], vec![]);
        // the time is taken before the reading: what comes in between is seen the next time
        let mut note = |p: PathBuf| {
            let t = changed(&p);
            times.push((p, t))
        };
        for d in dirs {
            let root = d.join("applications");
            // written anew after a program is changed in its place, which the folder itself does not show
            note(root.join("mimeinfo.cache"));
            let mut todo = vec![root.clone()];
            while let Some(d) = todo.pop() {
                note(d.clone());
                for e in fs::read_dir(d).into_iter().flatten().flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        todo.push(p);
                        continue;
                    }
                    if p.extension().is_none_or(|e| e != "desktop") {
                        continue;
                    }
                    let id = p
                        .strip_prefix(&root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('/', "-");
                    if seen.insert(id.clone())
                        && let Some(x) = parse(&p, id)
                    {
                        v.push(x)
                    }
                }
            }
        }
        v.sort_by_key(|a| a.name.to_lowercase());
        Self {
            list: Arc::new(v),
            times,
        }
    }
    fn stale(&self) -> bool {
        self.times.iter().any(|(p, t)| changed(p) != *t)
    }
}

/// every program once, the user's own files first; read again when their folders changed, or when asked to
pub fn all(fresh: bool) -> Arc<Vec<App>> {
    static A: Mutex<Option<Programs>> = Mutex::new(None);
    let mut a = A.lock().unwrap();
    if let Some(p) = &*a
        && !fresh
        && !p.stale()
    {
        return p.list.clone();
    }
    a.insert(Programs::read(&data_dirs())).list.clone()
}

fn lists() -> Vec<PathBuf> {
    let mut v = vec![config_home().join("mimeapps.list")];
    v.extend(
        data_dirs()
            .iter()
            .map(|d| d.join("applications/mimeapps.list")),
    );
    v
}

/// ids of a section for a type
fn listed(section: &str, mime: &str) -> Vec<String> {
    let mut v = vec![];
    for f in lists() {
        let mut on = false;
        for l in fs::read_to_string(f).unwrap_or_default().lines() {
            if l.starts_with('[') {
                on = l.trim() == section;
                continue;
            }
            if on
                && let Some((m, ids)) = l.split_once('=')
                && m.trim() == mime
            {
                v.extend(
                    ids.split(';')
                        .map(str::trim)
                        .filter(|i| !i.is_empty())
                        .map(str::to_string),
                );
            }
        }
    }
    v
}

/// programs for a type, the one that opens it by itself first
pub fn for_mime(mime: &str) -> Vec<App> {
    let all = all(false);
    let mut ids: Vec<String> = vec![];
    let gone = listed("[Removed Associations]", mime);
    let types = line(mime);
    let mut add = |id: String| {
        if !ids.contains(&id) && !gone.contains(&id) {
            ids.push(id)
        }
    };
    for t in &types {
        for i in listed("[Default Applications]", t) {
            add(i)
        }
    }
    for t in &types {
        for i in listed("[Added Associations]", t) {
            add(i)
        }
        for a in all.iter().filter(|a| a.mimes.contains(t)) {
            add(a.id.clone())
        }
    }
    ids.iter()
        .filter_map(|i| all.iter().find(|a| &a.id == i))
        .cloned()
        .collect()
}

pub fn set_default(mime: &str, id: &str) -> bool {
    Command::new("xdg-mime")
        .args(["default", id, mime])
        .status()
        .is_ok_and(|s| s.success())
}

/// the words of an Exec line, with their quotes read
fn words(s: &str) -> Vec<String> {
    let (mut v, mut w, mut q, mut any) = (vec![], String::new(), false, false);
    let mut i = s.chars();
    while let Some(c) = i.next() {
        match c {
            '"' => {
                q = !q;
                any = true
            }
            '\\' => {
                if let Some(c) = i.next() {
                    w.push(c)
                }
            }
            ' ' | '\t' if !q => {
                if any || !w.is_empty() {
                    v.push(std::mem::take(&mut w));
                    any = false
                }
            }
            c => w.push(c),
        }
    }
    if any || !w.is_empty() {
        v.push(w)
    }
    v
}

pub fn command(app: &App, files: &[PathBuf]) -> Vec<Vec<String>> {
    let w = words(&app.exec);
    let single = !w.iter().any(|x| x == "%F" || x == "%U") && files.len() > 1;
    let sets: Vec<&[PathBuf]> = if single {
        files.chunks(1).collect()
    } else {
        vec![files]
    };
    sets.into_iter()
        .map(|f| {
            let mut out = vec![];
            let mut put = false;
            for x in &w {
                match x.as_str() {
                    "%F" | "%f" => {
                        out.extend(f.iter().map(|p| p.display().to_string()));
                        put = true
                    }
                    "%U" | "%u" => {
                        out.extend(f.iter().map(|p| uri(p)));
                        put = true
                    }
                    "%i" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {}
                    "%c" => out.push(app.name.clone()),
                    "%k" => out.push(app.file.display().to_string()),
                    x => out.push(match f.first() {
                        Some(p) if x.contains("%f") || x.contains("%F") => {
                            put = true;
                            x.replace("%f", &p.display().to_string())
                                .replace("%F", &p.display().to_string())
                        }
                        Some(p) if x.contains("%u") || x.contains("%U") => {
                            put = true;
                            x.replace("%u", &uri(p)).replace("%U", &uri(p))
                        }
                        _ => x.replace("%%", "%"),
                    }),
                }
            }
            if !put {
                out.extend(f.iter().map(|p| p.display().to_string()))
            }
            out
        })
        .collect()
}

/// a program that lives on without us
pub fn start(args: &[String], dir: Option<&Path>) -> std::io::Result<()> {
    let Some((a, r)) = args.split_first() else {
        return Ok(());
    };
    let mut c = Command::new(a);
    if crate::LEAN.load(std::sync::atomic::Ordering::Relaxed) {
        c.env_remove(crate::EGL);
    }
    c.args(r)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(d) = dir {
        c.current_dir(d);
    } else {
        c.current_dir(home());
    }
    // SAFETY: only setsid runs between fork and exec
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        })
    };
    let mut p = c.spawn()?;
    std::thread::spawn(move || p.wait());
    Ok(())
}

pub fn terminal(choice: &str) -> String {
    if !choice.is_empty() {
        return choice.into();
    }
    coral::desktop::terminal()
}

pub fn run(app: &App, files: &[PathBuf], term: &str) -> std::io::Result<()> {
    let dir = files
        .first()
        .and_then(|f| f.parent())
        .filter(|d| d.is_dir());
    for mut c in command(app, files) {
        if app.terminal {
            c.splice(0..0, [terminal(term), "-e".into()]);
        }
        start(&c, dir)?;
    }
    Ok(())
}

pub fn open(files: &[PathBuf], term: &str) -> Result<(), String> {
    // files of one type go together to one program
    let mut by: Vec<(App, Vec<PathBuf>)> = vec![];
    for f in files {
        let m = mime_of(f);
        let Some(a) = for_mime(&m).into_iter().next() else {
            return Err(format!("no program opens {m}"));
        };
        match by.iter_mut().find(|b| b.0.id == a.id) {
            Some(b) => b.1.push(f.clone()),
            None => by.push((a, vec![f.clone()])),
        }
    }
    for (a, f) in by {
        run(&a, &f, term).map_err(|e| format!("{}: {e}", a.name))?
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app(e: &str) -> App {
        App {
            id: "x".into(),
            name: "X".into(),
            exec: e.into(),
            icon: None,
            mimes: vec![],
            shown: true,
            terminal: false,
            file: "/x".into(),
        }
    }
    #[test]
    fn lines() {
        let f = [PathBuf::from("/a b"), PathBuf::from("/c")];
        assert_eq!(
            command(&app("p --x %U"), &f),
            [["p", "--x", "file:///a%20b", "file:///c"]]
        );
        assert_eq!(command(&app("sh -c \"echo \\\"hi\\\"\" %f"), &f).len(), 2);
        assert_eq!(command(&app("p"), &f), [["p", "/a b"], ["p", "/c"]]);
        assert_eq!(command(&app("p file=%f"), &f[..1]), [["p", "file=/a b"]]);
    }
    #[test]
    fn types() {
        assert_eq!(
            mime_by_name("a.tar.gz").unwrap(),
            "application/x-compressed-tar"
        );
        assert_eq!(mime_by_name("A.PNG").unwrap(), "image/png");
        assert!(line("text/x-python").contains(&"text/plain".to_string()));
    }
    #[test]
    fn installed_later() {
        let d = std::env::temp_dir().join(format!("reef-burrow-apps-{}", std::process::id()));
        let (a, b) = (d.join("a"), d.join("b"));
        let apps = a.join("applications");
        let sub = apps.join("sub");
        fs::create_dir_all(&sub).unwrap();
        let put = |p: PathBuf, n: &str| {
            fs::write(
                p,
                format!("[Desktop Entry]\nType=Application\nName={n}\nExec=x %U\n"),
            )
            .unwrap()
        };
        // an old time, so that a quick change does not fall into the same tick
        let old = |p: &Path| {
            fs::File::open(p)
                .unwrap()
                .set_modified(SystemTime::UNIX_EPOCH)
                .unwrap()
        };
        let read = || {
            let p = Programs::read(&[a.clone(), b.clone()]);
            assert!(!p.stale());
            p
        };
        let ids = |p: &Programs| p.list.iter().map(|a| a.id.clone()).collect::<Vec<_>>();
        put(apps.join("one.desktop"), "one");
        old(&apps);
        old(&sub);
        let p = read();
        assert_eq!(ids(&p), ["one.desktop"]);
        put(apps.join("two.desktop"), "two");
        assert!(p.stale());
        old(&apps);
        let p = read();
        assert_eq!(ids(&p), ["one.desktop", "two.desktop"]);
        // in a folder below
        put(sub.join("three.desktop"), "three");
        assert!(p.stale());
        let p = read();
        assert!(ids(&p).contains(&"sub-three.desktop".to_string()));
        // changed in its place, and the cache of types written after it
        put(apps.join("one.desktop"), "uno");
        fs::write(apps.join("mimeinfo.cache"), "").unwrap();
        assert!(p.stale());
        // a folder that was not there at all
        let p = read();
        fs::create_dir_all(b.join("applications")).unwrap();
        assert!(p.stale());
        fs::remove_dir_all(&d).unwrap();
    }
}
