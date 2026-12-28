//! programs: the catalog of the repositories, the aur and flathub, what is installed, what is new, and the way back
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use anchor::Updates;
use coral::desktop::{in_terminal, which};
use coral::input::{Input, InputEvent};
use coral::kit::*;
use coral::model::{Entry, plural, size_text};
use coral::motion::{key, warm};
use coral::text::tags_off;
use coral::theme::{Theme, mix};
use coral::thumbs::Thumbs;
use coral::win::*;
use gpui::prelude::*;
use gpui::*;
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pkg {
    pub repo: String,
    pub name: String,
    pub ver: String,
    pub size: u64,
    pub url: String,
    pub about: String,
    pub title: String,
    pub words: String,
    pub icon: Option<PathBuf>,
    pub cats: Vec<String>,
    pub votes: u64,
    pub sure: bool,
}
#[derive(Clone, Debug)]
pub struct Have {
    ver: String,
    own: bool,
    size: u64,
    mine: bool,
}
#[derive(Default)]
pub struct All {
    pub pkgs: Vec<Pkg>,
    pub at: HashMap<String, usize>,
    pub apps: Vec<usize>,
    pub flats: Vec<usize>,
    pub have: HashMap<String, Have>,
}

const CATS: [(&str, &str); 8] = [
    ("internet", "Network"),
    ("pictures", "Graphics"),
    ("sound and films", "AudioVideo"),
    ("work", "Office"),
    ("games", "Game"),
    ("making", "Development"),
    ("learning", "Education"),
    ("tools", "Utility"),
];
const PICKS: [&str; 30] = [
    "firefox",
    "telegram-desktop",
    "discord",
    "vlc",
    "gimp",
    "krita",
    "blender",
    "inkscape",
    "libreoffice-fresh",
    "obs-studio",
    "audacity",
    "kdenlive",
    "steam",
    "lutris",
    "qbittorrent",
    "thunderbird",
    "darktable",
    "godot",
    "code",
    "signal-desktop",
    "element-desktop",
    "chromium",
    "handbrake",
    "ardour",
    "freecad",
    "supertuxkart",
    "0ad",
    "calibre",
    "filezilla",
    "remmina",
];

const FLATS: [&str; 30] = [
    "com.spotify.Client",
    "org.telegram.desktop",
    "com.discordapp.Discord",
    "org.mozilla.firefox",
    "com.valvesoftware.Steam",
    "org.videolan.VLC",
    "com.obsproject.Studio",
    "org.gimp.GIMP",
    "org.inkscape.Inkscape",
    "org.blender.Blender",
    "org.libreoffice.LibreOffice",
    "org.kde.kdenlive",
    "org.kde.krita",
    "com.usebottles.bottles",
    "com.heroicgameslauncher.hgl",
    "net.lutris.Lutris",
    "org.prismlauncher.PrismLauncher",
    "com.github.tchx84.Flatseal",
    "org.signal.Signal",
    "im.riot.Riot",
    "us.zoom.Zoom",
    "com.slack.Slack",
    "org.onlyoffice.desktopeditors",
    "org.audacityteam.Audacity",
    "org.qbittorrent.qBittorrent",
    "org.localsend.localsend_app",
    "com.bitwarden.desktop",
    "org.mozilla.thunderbird",
    "org.freecad.FreeCAD",
    "org.godotengine.Godot",
];
fn hub() -> PathBuf {
    Path::new("/var/lib/flatpak/appstream/flathub")
        .join(std::env::consts::ARCH)
        .join("active")
}
/// flatpak itself, flathub and its catalog
const SETUP: &str = "command -v flatpak >/dev/null || pacman \
                -S --needed --noconfirm flatpak || { \
                echo flatpak has to be installed first; \
                exit 1; }; flatpak remote-add --system \
                --if-not-exists flathub \
                https://dl.flathub.org/repo/flathub.flatpakrepo \
                && flatpak update --system --appstream \
                --noninteractive";

/// what the window is asked to show: by the hub, a terminal, or a second start of it
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Want {
    pub tab: Option<usize>,
    pub flat: bool,
    pub kind: Option<usize>,
    pub show: Option<String>,
    pub find: Option<String>,
}
pub const TABS: [&str; 3] = ["discover", "installed", "updates"];

pub fn want(args: &[String]) -> Want {
    let mut w = Want::default();
    let mut a = args.iter();
    while let Some(x) = a.next() {
        match x.as_str() {
            "--tab" => w.tab = a.next().and_then(|n| TABS.iter().position(|t| t == n)),
            "--show" => w.show = a.next().cloned(),
            "--kind" => {
                w.kind = a
                    .next()
                    .and_then(|n| CATS.iter().position(|c| c.0 == n))
                    .map(|i| i + 1)
            }
            "--flatpak" => w.flat = true,
            x if x.starts_with("--") => {}
            _ => w.find = Some(x.clone()),
        }
    }
    w
}

fn door() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("reef-cove.sock"))
}

/// one window for all: when it is open already it takes the wish and comes to the front
pub fn elsewhere(args: &[String]) -> bool {
    use std::io::Write;
    let Some(mut s) = door().and_then(|d| std::os::unix::net::UnixStream::connect(d).ok()) else {
        return false;
    };
    if s.write_all(serde_json::to_string(args).unwrap_or_default().as_bytes())
        .is_err()
    {
        return false;
    }
    let v: Value = told_by("niri", &["msg", "--json", "windows"], "")
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    if let Some(id) = v
        .as_array()
        .and_then(|v| {
            v.iter()
                .find(|w| w["app_id"] == coral::app::id("cove").as_str())
        })
        .and_then(|w| w["id"].as_u64())
    {
        told_by(
            "niri",
            &["msg", "action", "focus-window", "--id", &id.to_string()],
            "",
        )
        .ok();
    }
    true
}

/// the programs of appstream: package → name, words, picture, kinds
pub fn catalog(xml: &str, icons: &Path) -> Vec<(String, Pkg)> {
    xml.split("<component ")
        .skip(1)
        .filter(|c| {
            c.split('>')
                .next()
                .is_some_and(|h| h.contains("type=\"desktop"))
        })
        .filter_map(|c| {
            let tag = |t: &str| {
                let i = c.find(&format!("<{t}>"))? + t.len() + 2;
                Some(tags_off(&c[i..i + c[i..].find(&format!("</{t}>"))?]))
            };
            let icon = c
                .split("<icon ")
                .skip(1)
                .filter(|i| {
                    i.split('>')
                        .next()
                        .is_some_and(|h| h.contains("type=\"cached\"") && !h.contains("scale="))
                })
                .filter_map(|i| {
                    let n = |k: &str| i.split_once(&format!("{k}=\""))?.1.split('"').next();
                    Some((
                        n("width")?.parse::<u32>().ok()?,
                        i[i.find('>')? + 1..].split('<').next()?.to_string(),
                    ))
                })
                .filter(|x| x.0 <= 128)
                .max_by_key(|x| x.0)
                .map(|(w, f)| icons.join(format!("{w}x{w}")).join(f));
            let about = c
                .find("<description>")
                .and_then(|i| Some(&c[i..i + c[i..].find("</description>")?]))
                .map(|d| {
                    d.split("</p>")
                        .map(tags_off)
                        .filter(|p| !p.is_empty())
                        .take(6)
                        .collect::<Vec<_>>()
                        .join("\n\n")
                })
                .unwrap_or_default();
            // on flathub it is called by its id, and knows more about itself
            let (name, repo) = match c.split_once("<bundle type=\"flatpak\"") {
                Some((_, b)) => (
                    b.split_once("app/")?.1.split('/').next()?.to_string(),
                    "flatpak",
                ),
                None => (tag("pkgname")?, ""),
            };
            let ver = c
                .split("<release ")
                .nth(1)
                .and_then(|r| {
                    r.split('>')
                        .next()?
                        .split_once("version=\"")?
                        .1
                        .split('"')
                        .next()
                        .map(str::to_string)
                })
                .filter(|_| !repo.is_empty())
                .unwrap_or_default();
            let url = c
                .split_once("<url type=\"homepage\">")
                .and_then(|u| u.1.split('<').next())
                .map(tags_off)
                .unwrap_or_default();
            Some((
                name.clone(),
                Pkg {
                    name,
                    repo: repo.into(),
                    ver,
                    url,
                    sure: c.contains("\"flathub::verification::verified\">true"),
                    title: tag("name")?,
                    about: tag("summary").unwrap_or_default(),
                    words: about,
                    icon,
                    cats: c
                        .split("<category>")
                        .skip(1)
                        .filter_map(|x| x.split('<').next())
                        .map(str::to_string)
                        .collect(),
                    ..Pkg::default()
                },
            ))
        })
        .collect()
}

pub fn rows(t: &str) -> Vec<Pkg> {
    t.lines()
        .filter_map(|l| {
            let v: Vec<&str> = l.splitn(6, '\t').collect();
            let [repo, name, ver, size, url, about] = v[..] else {
                return None;
            };
            Some(Pkg {
                repo: repo.into(),
                name: name.into(),
                ver: ver.into(),
                size: size.parse().unwrap_or(0),
                url: url.into(),
                about: about.into(),
                title: name.into(),
                ..Pkg::default()
            })
        })
        .collect()
}

fn have() -> HashMap<String, Have> {
    told_by("expac", &["-Q", "%n\t%v\t%w\t%m"], "")
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let v: Vec<&str> = l.split('\t').collect();
            let [n, ver, why, size] = v[..] else {
                return None;
            };
            Some((
                n.into(),
                Have {
                    ver: ver.into(),
                    own: why == "explicit",
                    size: size.parse().unwrap_or(0),
                    mine: false,
                },
            ))
        })
        .collect()
}

/// "id<tab>version<tab>whose", as flatpak lists them
pub fn flats(t: &str) -> Vec<(String, Have)> {
    t.lines()
        .filter_map(|l| {
            let mut v = l.split('\t');
            let id = v.next().filter(|i| i.contains('.'))?;
            Some((
                id.into(),
                Have {
                    ver: v.next().unwrap_or("").into(),
                    own: true,
                    size: 0,
                    mine: v.next() == Some("user"),
                },
            ))
        })
        .collect()
}

/// "Download Size: 127.7 MB" of `flatpak remote-info`
pub fn told_line<'a>(t: &'a str, k: &str) -> &'a str {
    t.lines()
        .filter_map(|l| l.trim().split_once(": "))
        .find(|x| x.0 == k)
        .map(|x| x.1.trim())
        .unwrap_or("")
}

fn read() -> All {
    let mut a = All {
        have: have(),
        ..All::default()
    };
    for p in rows(&told_by("expac", &["-S", "%r\t%n\t%v\t%m\t%u\t%d"], "").unwrap_or_default()) {
        if !a.at.contains_key(&p.name) {
            a.at.insert(p.name.clone(), a.pkgs.len());
            a.pkgs.push(p)
        }
    }
    for r in ["core", "extra", "multilib"] {
        let x = coral::thumbs::output(
            Command::new("zcat").arg(format!("/usr/share/swcatalog/xml/{r}.xml.gz")),
            20,
        )
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
        for (n, p) in catalog(
            &x,
            &Path::new("/usr/share/swcatalog/icons").join(format!("archlinux-arch-{r}")),
        ) {
            let Some(&i) = a.at.get(&n) else { continue };
            let o = &mut a.pkgs[i];
            // a package with many programs keeps the one that is called like it
            if o.icon.is_some() && !n.starts_with(&p.title.to_lowercase()) {
                continue;
            }
            (o.title, o.icon, o.cats, o.words) = (p.title, p.icon, p.cats, p.words);
            if !p.about.is_empty() {
                o.about = p.about
            }
            if !a.apps.contains(&i) {
                a.apps.push(i)
            }
        }
    }
    a.have.extend(flats(
        &told_by(
            "flatpak",
            &[
                "list",
                "--app",
                "--columns=application,version,installation",
            ],
            "",
        )
        .unwrap_or_default(),
    ));
    let x = std::fs::read_to_string(hub().join("appstream.xml"))
        .or_else(|_| {
            told_by(
                "zcat",
                &[&hub().join("appstream.xml.gz").display().to_string()],
                "",
            )
            .map_err(std::io::Error::other)
        })
        .unwrap_or_default();
    for (n, p) in catalog(&x, &hub().join("icons")) {
        if p.repo == "flatpak" && !a.at.contains_key(&n) {
            a.at.insert(n, a.pkgs.len());
            a.flats.push(a.pkgs.len());
            a.pkgs.push(p)
        }
    }
    let v = &a.pkgs;
    a.apps.sort_by_key(|i| v[*i].title.to_lowercase());
    a.flats.sort_by_key(|i| v[*i].title.to_lowercase());
    a
}

pub fn aur(json: &str) -> Vec<Pkg> {
    let v: Value = serde_json::from_str(json).unwrap_or_default();
    let s = |r: &Value, k: &str| r[k].as_str().unwrap_or("").to_string();
    let mut v: Vec<Pkg> = v["results"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| Pkg {
            repo: "aur".into(),
            name: s(r, "Name"),
            title: s(r, "Name"),
            ver: s(r, "Version"),
            url: s(r, "URL"),
            about: s(r, "Description"),
            votes: r["NumVotes"].as_u64().unwrap_or(0),
            ..Pkg::default()
        })
        .collect();
    v.sort_by_key(|p| std::cmp::Reverse(p.votes));
    v
}

/// "gtk3-1:3.24.1-2-x86_64.pkg.tar.zst" → the name and the version
pub fn kept(f: &str) -> Option<(String, String)> {
    let s = f
        .split(".pkg.tar")
        .next()
        .filter(|s| s.len() < f.len() && !f.ends_with(".sig"))?;
    let mut v = s.rsplitn(4, '-');
    let (_, r, ver, n) = (v.next()?, v.next()?, v.next()?, v.next()?);
    Some((n.into(), format!("{ver}-{r}")))
}

fn score(p: &Pkg, q: &str) -> Option<i32> {
    let flat = p.repo == "flatpak";
    let t = p.title.to_lowercase();
    // "org." and "desktop" are in every id: it counts only when it is typed whole
    let n = if flat && !p.name.eq_ignore_ascii_case(q) {
        t.clone()
    } else {
        p.name.to_lowercase()
    };
    let app = if flat {
        22
    } else if p.icon.is_some() {
        30
    } else {
        0
    };
    if n == q || t == q {
        Some(200 + app)
    } else if n.starts_with(q) || t.starts_with(q) {
        Some(100 + app - n.len() as i32 / 2)
    } else if n.contains(q) || t.contains(q) {
        Some(60 + app - n.len() as i32 / 2)
    } else if p.about.to_lowercase().contains(q) {
        Some(10 + app)
    } else {
        None
    }
}

/// what flathub says about one program
#[derive(Clone, Debug, Default)]
struct Flat {
    load: String,
    room: String,
    base: String,
    there: bool,
}
struct Job {
    what: String,
    lines: Vec<String>,
    over: Option<bool>,
}

pub struct Store {
    core: Core<Store>,
    all: Arc<All>,
    ready: bool,
    tab: usize,
    cat: usize,
    from: usize,
    flat: Option<Flat>,
    wish: Option<String>,
    stamp: Option<std::time::SystemTime>,
    find: Entity<Input>,
    shown: Vec<Pkg>,
    aur: Vec<Pkg>,
    asked: String,
    one: Option<Pkg>,
    needs: String,
    old: Vec<(String, PathBuf)>,
    news: Value,
    looks: bool,
    job: Option<Job>,
    log: bool,
    scroll: UniformListScrollHandle,
    _subs: Vec<Subscription>,
}

impl Win for Store {
    const TITLE: &'static str = "cove";
    const ICON: &'static str = "shopping-bag";
    fn core(&mut self) -> &mut Core<Self> {
        &mut self.core
    }
    fn may_close(&mut self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.busy() {
            self.say("the packages are still being changed", "package", cx);
            false
        } else {
            true
        }
    }
    fn key(
        &mut self,
        k: &str,
        m: Modifiers,
        typing: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if k == "escape" && self.log {
            self.log = false;
            cx.notify();
            return true;
        }
        if k == "escape" && self.one.take().is_some() {
            cx.notify();
            return true;
        }
        if m.control && k == "f" || !typing && k == "/" {
            let f = self.find.read(cx).focus.clone();
            w.focus(&f, cx);
            return true;
        }
        if typing {
            return false;
        }
        match k {
            "1" | "2" | "3" => {
                self.go(k.parse::<usize>().unwrap() - 1, cx);
                true
            }
            "u" if has_hub() => {
                self.back_to_hub(cx);
                true
            }
            _ => false,
        }
    }
}

impl Store {
    pub fn new(want: Want, window: &mut Window, cx: &mut Context<Self>) -> Store {
        let find = cx.new(|cx| Input::new("", "find a program", window, cx));
        let sub = cx.subscribe_in(&find, window, |s, _, e, w, cx| match e {
            InputEvent::Changed => {
                if s.tab == 2 {
                    s.tab = 0
                }
                s.one = None;
                s.sift(cx)
            }
            InputEvent::Cancel => {
                if s.log {
                    s.log = false;
                    cx.notify()
                } else if s.one.take().is_some() {
                    cx.notify()
                } else {
                    let f = s.core.focus.clone();
                    w.focus(&f, cx)
                }
            }
            _ => {}
        });
        let mut s = Store {
            core: Core::new(window, cx),
            all: Arc::default(),
            ready: false,
            tab: 0,
            cat: 0,
            from: if cfg!(test) || which("pacman").is_some() {
                0
            } else {
                2
            },
            flat: None,
            wish: None,
            stamp: None,
            find,
            shown: vec![],
            aur: vec![],
            asked: String::new(),
            one: None,
            needs: String::new(),
            old: vec![],
            news: Value::Null,
            looks: false,
            job: None,
            log: false,
            scroll: UniformListScrollHandle::new(),
            _subs: vec![sub],
        };
        let f = s.find.read(cx).focus.clone();
        window.focus(&f, cx);
        later(cx, read, |s, a, cx| {
            s.all = Arc::new(a);
            s.ready = true;
            s.sift(cx);
            s.grant(cx)
        });
        s.take(want, cx);
        if !cfg!(test) {
            s.listen(cx)
        }
        s
    }

    fn take(&mut self, w: Want, cx: &mut Context<Self>) {
        if w == Want::default() {
            return;
        }
        let q = w.find.unwrap_or_default();
        self.find.update(cx, |f, cx| f.set(&q, cx));
        self.log = false;
        if w.flat {
            self.from = 2;
            self.cat = 0
        }
        if let Some(k) = w.kind {
            self.from = 0;
            self.cat = k
        }
        self.wish = w.show;
        self.go(w.tab.unwrap_or(0), cx);
        self.grant(cx);
    }

    /// the program it was asked for, as soon as the lists are here
    fn grant(&mut self, cx: &mut Context<Self>) {
        if !self.ready {
            return;
        }
        if let Some(n) = self.wish.take() {
            let p = self.named(&n);
            self.show(p, cx)
        }
    }
    fn named(&self, n: &str) -> Pkg {
        self.all
            .at
            .get(n)
            .map(|i| self.all.pkgs[*i].clone())
            .unwrap_or_else(|| {
                let h = self.all.have.get(n);
                Pkg {
                    repo: "aur".into(),
                    name: n.into(),
                    title: n.into(),
                    ver: h.map(|h| h.ver.clone()).unwrap_or_default(),
                    size: h.map(|h| h.size).unwrap_or(0),
                    ..Pkg::default()
                }
            })
    }

    /// wishes of later starts, and the list of updates, which the hub writes too
    fn listen(&mut self, cx: &mut Context<Self>) {
        let (tx, rx) = async_channel::unbounded::<Want>();
        if let Some(d) = door() {
            std::fs::remove_file(&d).ok();
            if let Ok(l) = std::os::unix::net::UnixListener::bind(&d) {
                std::thread::spawn(move || {
                    for mut s in l.incoming().flatten() {
                        s.set_read_timeout(Some(Duration::from_secs(1))).ok();
                        let mut t = String::new();
                        if std::io::Read::read_to_string(&mut s, &mut t).is_ok()
                            && let Ok(a) = serde_json::from_str::<Vec<String>>(&t)
                        {
                            tx.send_blocking(want(&a)).ok();
                        }
                    }
                });
            }
        }
        cx.spawn(async move |this, cx| {
            while let Ok(w) = rx.recv().await {
                if this
                    .update(cx, |s, cx| {
                        s.take(w, cx);
                        cx.notify()
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                if this
                    .update(cx, |s, cx| {
                        if s.tab == 2
                            && std::fs::metadata(news_file())
                                .and_then(|m| m.modified())
                                .ok()
                                != s.stamp
                        {
                            s.read_news();
                            cx.notify()
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    /// back to the page of the shell this belongs to
    fn back_to_hub(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = start("shell-panel", &["updates"]) {
            self.wrong(e, cx)
        }
    }

    fn busy(&self) -> bool {
        self.job.as_ref().is_some_and(|j| j.over.is_none())
    }
    fn go(&mut self, i: usize, cx: &mut Context<Self>) {
        self.tab = i;
        self.one = None;
        if i == 2 {
            self.read_news()
        }
        self.sift(cx)
    }
    fn read_news(&mut self) {
        self.stamp = std::fs::metadata(news_file())
            .and_then(|m| m.modified())
            .ok();
        self.news = std::fs::read_to_string(news_file())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(Value::Null)
    }

    fn sift(&mut self, cx: &mut Context<Self>) {
        let q = self.find.read(cx).text().trim().to_lowercase();
        let a = self.all.clone();
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        let mine = self.tab == 1;
        self.shown = if q.is_empty() {
            if mine {
                let mut v: Vec<Pkg> = a
                    .have
                    .iter()
                    .filter(|h| h.1.own)
                    .map(|(n, _)| self.named(n))
                    .collect();
                v.sort_by_key(|p| (p.icon.is_none(), p.title.to_lowercase()));
                v
            } else if self.cat == 0 {
                if self.from == 2 { &FLATS } else { &PICKS }
                    .iter()
                    .filter_map(|n| a.at.get(*n))
                    .map(|i| a.pkgs[*i].clone())
                    .collect()
            } else {
                let kind = |v: &[usize]| {
                    v.iter()
                        .map(|i| &a.pkgs[*i])
                        .filter(|p| p.cats.iter().any(|c| c == CATS[self.cat - 1].1))
                        .cloned()
                        .collect::<Vec<Pkg>>()
                };
                let mut v = if self.from == 2 {
                    vec![]
                } else {
                    kind(&a.apps)
                };
                if self.from != 1 {
                    // the same program from the repositories is enough
                    let there: std::collections::HashSet<String> =
                        v.iter().map(|p| p.title.to_lowercase()).collect();
                    v.extend(
                        kind(&a.flats)
                            .into_iter()
                            .filter(|p| !there.contains(&p.title.to_lowercase())),
                    );
                    v.sort_by_key(|p| p.title.to_lowercase());
                }
                v
            }
        } else {
            let mut v: Vec<(i32, &Pkg)> = a
                .pkgs
                .iter()
                .filter(|p| {
                    if mine {
                        a.have.contains_key(&p.name)
                    } else {
                        self.from == 0 || (self.from == 2) == (p.repo == "flatpak")
                    }
                })
                .filter_map(|p| Some((score(p, &q)?, p)))
                .collect();
            v.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
            v.into_iter().take(300).map(|x| x.1.clone()).collect()
        };
        // the aur is asked when the typing is over
        self.aur.clear();
        self.asked = q.clone();
        if q.len() > 2
            && !mine
            && self.from != 2
            && !cfg!(test)
            && q.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.+@".contains(c))
        {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(450))
                    .await;
                if !this.read_with(cx, |s, _| s.asked == q).unwrap_or(false) {
                    return;
                }
                let u = format!("https://aur.archlinux.org/rpc/v5/search/{q}?by=name-desc");
                let v = coral::off(move || {
                    aur(&told_by("curl", &["-fsS", "-m", "8", "--", &u], "").unwrap_or_default())
                })
                .await;
                this.update(cx, |s, cx| {
                    if s.asked == q {
                        let a = s.all.clone();
                        s.aur = v
                            .into_iter()
                            .filter(|p| !a.at.contains_key(&p.name))
                            .take(80)
                            .collect();
                        cx.notify()
                    }
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    fn show(&mut self, p: Pkg, cx: &mut Context<Self>) {
        self.needs.clear();
        self.old.clear();
        self.flat = None;
        if p.repo == "flatpak" {
            let n = p.name.clone();
            self.one = Some(p);
            later(
                cx,
                move || {
                    let t = told_by("flatpak", &["remote-info", "--system", "flathub", &n], "")
                        .unwrap_or_default();
                    let base = told_line(&t, "Runtime").to_string();
                    let there =
                        !base.is_empty() && told_by("flatpak", &["info", &base], "").is_ok();
                    (
                        n,
                        Flat {
                            load: told_line(&t, "Download Size").into(),
                            room: told_line(&t, "Installed Size").into(),
                            base,
                            there,
                        },
                    )
                },
                |s, (n, f), _| {
                    if s.one.as_ref().is_some_and(|p| p.name == n) {
                        s.flat = Some(f)
                    }
                },
            );
            cx.notify();
            return;
        }
        let (n, aur) = (p.name.clone(), p.repo == "aur");
        self.one = Some(p);
        later(
            cx,
            move || {
                let needs = if aur {
                    String::new()
                } else {
                    told_by(
                        "pacman",
                        &["-S", "--print", "--print-format", "%n %s", "--", &n],
                        "",
                    )
                    .unwrap_or_default()
                };
                let now = told_by("expac", &["-Q", "%v", &n], "").unwrap_or_default();
                let mut old: Vec<(String, PathBuf, std::time::SystemTime)> =
                    std::fs::read_dir("/var/cache/pacman/pkg")
                        .into_iter()
                        .flatten()
                        .flatten()
                        .filter_map(|e| {
                            let (a, v) = kept(&e.file_name().to_string_lossy())?;
                            (a == n && v != now.trim()).then_some((
                                v,
                                e.path(),
                                e.metadata().ok()?.modified().ok()?,
                            ))
                        })
                        .collect();
                old.sort_by_key(|x| std::cmp::Reverse(x.2));
                (
                    n,
                    needs,
                    old.into_iter().map(|x| (x.0, x.1)).collect::<Vec<_>>(),
                )
            },
            |s, (n, needs, old), _| {
                if s.one.as_ref().is_some_and(|p| p.name == n) {
                    s.needs = needs;
                    s.old = old
                }
            },
        );
        cx.notify();
    }

    // ─── work ───

    /// one change at a time; every line it says is kept
    fn work(
        &mut self,
        what: String,
        prog: &'static str,
        args: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        if self.busy() {
            return;
        }
        self.job = Some(Job {
            what,
            lines: vec![],
            over: None,
        });
        let (tx, rx) = async_channel::unbounded::<Result<String, bool>>();
        std::thread::spawn(move || {
            let mut c = Command::new(prog);
            c.args(&args)
                .env("LC_ALL", "C.UTF-8")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let mut p = match c.spawn() {
                Ok(p) => p,
                Err(e) => {
                    tx.send_blocking(Ok(format!("{prog}: {e}"))).ok();
                    tx.send_blocking(Err(false)).ok();
                    return;
                }
            };
            let (o, e, t2) = (
                p.stdout.take().unwrap(),
                p.stderr.take().unwrap(),
                tx.clone(),
            );
            let h = std::thread::spawn(move || {
                for l in BufReader::new(e).lines().map_while(Result::ok) {
                    t2.send_blocking(Ok(l)).ok();
                }
            });
            for l in BufReader::new(o).lines().map_while(Result::ok) {
                tx.send_blocking(Ok(l)).ok();
            }
            h.join().ok();
            tx.send_blocking(Err(p.wait().is_ok_and(|s| s.success())))
                .ok();
        });
        cx.spawn(async move |this, cx| {
            while let Ok(x) = rx.recv().await {
                let end = this.update(cx, |s, cx| {
                    let Some(j) = &mut s.job else { return true };
                    cx.notify();
                    match x {
                        Ok(l) => {
                            if !l.trim().is_empty() {
                                j.lines.push(l)
                            }
                            false
                        }
                        Err(good) => {
                            j.over = Some(good);
                            let what = j.what.clone();
                            let lost = j
                                .lines
                                .iter()
                                .any(|l| l.contains("404") || l.contains("failed retrieving"));
                            if good {
                                s.say(format!("{what}: done"), "check", cx)
                            } else {
                                s.wrong(
                                    if lost {
                                        format!(
                                            "{what}: the lists of packages are old, \
                update the system first"
                                        )
                                    } else {
                                        format!(
                                            "{what}: it did not work, “all it said” \
                tells why"
                                        )
                                    },
                                    cx,
                                )
                            }
                            later(cx, read, |s, a, cx| {
                                s.all = Arc::new(a);
                                s.sift(cx);
                                if let Some(p) = s.one.clone() {
                                    s.show(p, cx)
                                }
                            });
                            // one more or one less to update
                            later(
                                cx,
                                || Updates::find().run("recount"),
                                |s, _, _| s.read_news(),
                            );
                            true
                        }
                    }
                });
                if end.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn terminal(&mut self, args: &[&str], cx: &mut Context<Self>) {
        if let Err(e) = in_terminal(args) {
            self.wrong(e, cx)
        }
    }

    fn install(&mut self, p: &Pkg, cx: &mut Context<Self>) {
        let n = p.name.clone();
        if p.repo == "flatpak" {
            let f = self.flat.clone().unwrap_or_default();
            let text = format!(
                "{}{} It comes from flathub, {}, and runs in a box of its own.",
                if f.load.is_empty() {
                    String::new()
                } else {
                    format!("{} to download, {} on the disk.", f.load, f.room)
                },
                if f.there || f.base.is_empty() {
                    String::new()
                } else {
                    format!(
                        " The base it needs ({}) comes along, that can be some hundred megabytes more.",
                        f.base.split('/').next().unwrap_or("")
                    )
                },
                if p.sure {
                    "from the people who make it"
                } else {
                    "packed by somebody else than its makers"
                }
            );
            let title = p.title.clone();
            self.ask(
                &format!("install “{title}”?"),
                text.trim(),
                "install",
                false,
                move |s, _, cx| {
                    s.work(
                        format!("installing {title}"),
                        "flatpak",
                        [
                            "install",
                            "--system",
                            "-y",
                            "--noninteractive",
                            "flathub",
                            &n,
                        ]
                        .map(String::from)
                        .into(),
                        cx,
                    )
                },
                cx,
            );
            return;
        }
        if p.repo == "aur" {
            self.ask(
                &format!("build “{n}” from the aur?"),
                "Anybody can put packages there. A \
                terminal opens, it shows the recipe \
                before it is built.",
                "open the terminal",
                false,
                move |s, _, cx| match ["paru", "yay"].into_iter().find(|h| which(h).is_some()) {
                    Some(h) => s.terminal(&[h, "-S", "--", &n], cx),
                    None => s.wrong("paru or yay is needed to build from the aur", cx),
                },
                cx,
            );
            return;
        }
        let v: Vec<(&str, u64)> = self
            .needs
            .lines()
            .filter_map(|l| {
                let (a, b) = l.rsplit_once(' ')?;
                Some((a, b.parse().ok()?))
            })
            .collect();
        let more: Vec<&str> = v.iter().map(|x| x.0).filter(|x| *x != n).collect();
        let text = format!(
            "{} to download{}",
            size_text(v.iter().map(|x| x.1).sum()),
            if more.is_empty() {
                ".".into()
            } else {
                format!(
                    ". It brings {} along: {}",
                    plural(more.len(), "package"),
                    more.iter().take(14).copied().collect::<Vec<_>>().join(", ")
                )
            }
        );
        self.ask(
            &format!("install “{}”?", p.title),
            &text,
            "install",
            false,
            move |s, _, cx| {
                s.work(
                    format!("installing {n}"),
                    "pkexec",
                    ["pacman", "-S", "--noconfirm", "--needed", "--", &n]
                        .map(String::from)
                        .into(),
                    cx,
                )
            },
            cx,
        );
    }

    fn remove(&mut self, p: &Pkg, cx: &mut Context<Self>) {
        let (n, title) = (p.name.clone(), p.title.clone());
        if p.repo == "flatpak" {
            let whose = if self.all.have.get(&n).is_some_and(|h| h.mine) {
                "--user"
            } else {
                "--system"
            };
            let text = format!(
                "Your settings and files of it stay in ~/.var/app/{n}. Bases that no other program needs go too."
            );
            self.ask(
                &format!("remove “{title}”?"),
                &text,
                "remove",
                true,
                move |s, _, cx| {
                    s.work(
                        format!("removing {title}"),
                        "sh",
                        [
                            "-c",
                            "flatpak uninstall -y \
                --noninteractive \"$1\" --app \"$2\" && \
                flatpak uninstall -y \
                --noninteractive \"$1\" --unused",
                            "sh",
                            whose,
                            &n,
                        ]
                        .map(String::from)
                        .into(),
                        cx,
                    )
                },
                cx,
            );
            return;
        }
        later(
            cx,
            move || {
                let r = told_by(
                    "pacman",
                    &["-Rs", "--print", "--print-format", "%n", "--", &n],
                    "",
                );
                (n, r)
            },
            move |s, (n, r), cx| match r {
                Err(e) => s.wrong(
                    format!(
                        "{n} can't go: {}",
                        e.trim_start_matches("error: ").trim_start_matches(":: ")
                    ),
                    cx,
                ),
                Ok(t) => {
                    let v: Vec<&str> = t.lines().collect();
                    let text = format!("Your settings of it stay. These go: {}", v.join(", "));
                    s.ask(
                        &format!("remove “{title}”?"),
                        &text,
                        "remove",
                        true,
                        move |s, _, cx| {
                            s.work(
                                format!("removing {n}"),
                                "pkexec",
                                ["pacman", "-Rs", "--noconfirm", "--", &n]
                                    .map(String::from)
                                    .into(),
                                cx,
                            )
                        },
                        cx,
                    )
                }
            },
        );
    }

    // ─── drawing ───

    fn face(&self, p: &Pkg, size: f32, t: &Theme, cx: &mut Context<Self>) -> Div {
        let i = p
            .icon
            .as_ref()
            .and_then(|p| Entry::read(p))
            .and_then(|e| Thumbs::get(&e, false, cx));
        let d = div()
            .flex_none()
            .size(px(size))
            .flex()
            .items_center()
            .justify_center();
        match i {
            Some(i) => d.child(img(i).size_full().object_fit(ObjectFit::Contain)),
            None => d
                .rounded(px(size * 0.28))
                .bg(t.accent.alpha(0.13))
                .child(icon("package", size * 0.5, t.accent)),
        }
    }

    fn cell(&mut self, p: Pkg, w: f32, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let k = key(("pkg", &p.repo, &p.name));
        let there = self.all.have.contains_key(&p.name);
        let face = self.face(&p, 42., t, cx);
        let q = p.clone();
        warmed(
            div()
                .id(ElementId::Name(format!("pkg-{}", p.name).into()))
                .debug_selector({
                    let n = p.name.clone();
                    move || format!("pkg-{n}")
                }),
            k,
        )
        .w(px(w - 10.))
        .h(px(72.))
        .mr(px(10.))
        .px(px(13.))
        .rounded(px(16.))
        .bg(mix(t.card, t.control, warm(k)))
        .border_1()
        .border_color(t.line)
        .flex()
        .items_center()
        .gap(px(13.))
        .cursor_pointer()
        .child(face)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(one(p.title.clone()).font_weight(FontWeight::SEMIBOLD))
                .child(one(p.about.clone()).text_size(px(12.)).text_color(t.muted)),
        )
        .child(if there {
            icon("circle-check", 18., t.hue(140.)).into_any_element()
        } else if p.repo == "aur" || p.repo == "flatpak" {
            label(&p.repo, t).into_any_element()
        } else {
            div().into_any_element()
        })
        .on_click(cx.listener(move |s, _, _, cx| s.show(q.clone(), cx)))
        .into_any_element()
    }

    fn list(&mut self, wide: f32, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let cols = ((wide - 36.) / 310.).floor().max(1.) as usize;
        let w = (wide - 36.) / cols as f32;
        let mut v = self.shown.clone();
        v.extend(self.aur.clone());
        if !self.ready {
            return div()
                .p(px(26.))
                .child(soft("reading the lists of packages…", t))
                .into_any_element();
        }
        if self.from == 2 && self.tab == 0 && self.all.flats.is_empty() {
            let busy = self.busy();
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(14.))
                .child(
                    div()
                        .size(px(84.))
                        .rounded_full()
                        .bg(t.accent.alpha(0.1))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon("cube", 36., t.accent)),
                )
                .child(bold("programs of flathub", 16.))
                .child(soft(
                    "flatpak, flathub and its catalog have to come first",
                    t,
                ))
                .child(
                    button(
                        "flat-setup",
                        if busy { "coming…" } else { "bring them" },
                        true,
                        false,
                        t,
                    )
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.work(
                            "bringing flatpak".into(),
                            "pkexec",
                            ["sh", "-c", SETUP].map(String::from).into(),
                            cx,
                        )
                    })),
                )
                .into_any_element();
        }
        if v.is_empty() {
            return div()
                .p(px(26.))
                .child(soft("nothing like that", t))
                .into_any_element();
        }
        let (n, th) = (v.len().div_ceil(cols), t.clone());
        uniform_list(
            "packages",
            n,
            cx.processor(move |s, r: std::ops::Range<usize>, _, cx| {
                r.map(|i| {
                    div()
                        .h(px(82.))
                        .pl(px(18.))
                        .flex()
                        .children(
                            (i * cols..((i + 1) * cols).min(v.len()))
                                .map(|j| s.cell(v[j].clone(), w, &th, cx))
                                .collect::<Vec<_>>(),
                        )
                        .into_any_element()
                })
                .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .flex_1()
        .min_h_0()
        .into_any_element()
    }

    fn news_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let list = |k: &str| self.news[k].as_array().cloned().unwrap_or_default();
        let (a, b, f) = (list("repo"), list("aur"), list("flatpak"));
        let n = a.len() + b.len() + f.len();
        let when = self.news["checked"]
            .as_i64()
            .filter(|n| *n > 0)
            .map(coral::model::date_text)
            .unwrap_or("never".into());
        let snap = self.news["snapshot"] == true;
        let busy = self.busy();
        let mut rows = vec![];
        for (from, v) in [("", &a), ("aur", &b), ("flatpak", &f)] {
            for v in v {
                let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
                let id = if from == "flatpak" {
                    s("id")
                } else {
                    s("name")
                };
                let p = self.named(&id);
                let k = key(("news", from, &id));
                rows.push(
                    warmed(div().id(ElementId::Name(format!("news-{id}").into())), k)
                        .h(px(52.))
                        .px(px(16.))
                        .rounded(px(16.))
                        .bg(faint(t.control, warm(k)))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .cursor_pointer()
                        .child(self.face(&p, 28., t, cx))
                        .child(
                            one(if from == "flatpak" {
                                s("name")
                            } else {
                                p.title.clone()
                            })
                            .flex_1(),
                        )
                        .when(!from.is_empty(), |d| d.child(label(from, t)))
                        .map(|d| {
                            if s("old") == s("new") {
                                d.child(soft("a new build of the same version", t))
                            } else {
                                d.child(soft(s("old"), t))
                                    .child(icon("arrow-right", 13., t.muted))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(t.accent)
                                            .child(s("new")),
                                    )
                            }
                        })
                        .on_click(cx.listener(move |s, _, _, cx| s.show(p.clone(), cx))),
                );
            }
        }
        div()
            .id("news")
            .size_full()
            .overflow_y_scroll()
            .px(px(18.))
            .pb(px(18.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                card(t)
                    .flex_none()
                    .p(px(18.))
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(icon(
                        if n > 0 { "download" } else { "circle-check" },
                        28.,
                        t.accent,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(bold(
                                if n > 0 {
                                    plural(n, "update")
                                } else {
                                    "all up to date".into()
                                },
                                17.,
                            ))
                            .child(soft(
                                if snap {
                                    "this is a snapshot, updates would vanish on reboot".into()
                                } else {
                                    format!("checked {when}")
                                },
                                t,
                            )),
                    )
                    .child(
                        button(
                            "look",
                            if self.looks {
                                "looking…"
                            } else {
                                "look again"
                            },
                            false,
                            false,
                            t,
                        )
                        .on_click(cx.listener(|s, _, _, cx| {
                            if !s.looks {
                                s.looks = true;
                                cx.notify();
                                later(
                                    cx,
                                    || Updates::find().run("check"),
                                    |s, r, cx| {
                                        s.looks = false;
                                        s.read_news();
                                        if let Err(e) = r {
                                            s.wrong(e, cx)
                                        }
                                    },
                                )
                            }
                        })),
                    )
                    .when(!f.is_empty() && f.len() < n && !snap, |d| {
                        d.child(
                            button("update-flat", "only flatpak", false, false, t)
                                .when(busy, |d| d.opacity(0.4))
                                .on_click(cx.listener(|s, _, _, cx| s.update_flats(cx))),
                        )
                    })
                    .when(n > 0 && !snap, |d| {
                        let only = f.len() == n;
                        d.child(
                            button("update", "update all", true, false, t)
                                .when(busy, |d| d.opacity(0.4))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    if only {
                                        s.update_flats(cx)
                                    } else {
                                        s.terminal(
                                            &Updates::find()
                                                .command("upgrade")
                                                .iter()
                                                .map(String::as_str)
                                                .collect::<Vec<_>>(),
                                            cx,
                                        )
                                    }
                                })),
                        )
                    }),
            )
            .when(n > 0, |d| {
                d.child(
                    card(t)
                        .flex_none()
                        .p(px(4.))
                        .flex()
                        .flex_col()
                        .children(rows),
                )
            })
            .into_any_element()
    }

    /// they ask for no password and can't break the system: no terminal
    fn update_flats(&mut self, cx: &mut Context<Self>) {
        self.work(
            "updating flatpak".into(),
            "flatpak",
            ["update", "-y", "--noninteractive"]
                .map(String::from)
                .into(),
            cx,
        )
    }

    fn one_view(&mut self, p: Pkg, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let have = self.all.have.get(&p.name).cloned();
        let face = self.face(&p, 84., t, cx);
        let busy = self.busy();
        let (a, b, url, back) = (p.clone(), p.clone(), p.url.clone(), p.name.clone());
        let fact = |k: &str, v: String| {
            div()
                .flex()
                .justify_between()
                .gap(px(20.))
                .child(soft(k.to_string(), t))
                .child(one(v))
        };
        let mut act = div().flex().gap(px(8.));
        if have.is_some() {
            act = act.child(
                button("remove", "remove", false, true, t)
                    .when(busy, |d| d.opacity(0.4))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if !s.busy() {
                            s.remove(&a, cx)
                        }
                    })),
            )
        } else {
            act = act.child(
                button("install", "install", true, false, t)
                    .when(busy, |d| d.opacity(0.4))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if !s.busy() {
                            s.install(&b, cx)
                        }
                    })),
            )
        }
        let flat = p.repo == "flatpak";
        if flat && have.is_some() {
            let n = p.name.clone();
            act = act.child(button("open", "open", true, false, t).on_click(cx.listener(
                move |s, _, _, cx| {
                    if let Err(e) = start("flatpak", &["run", &n]) {
                        s.wrong(e, cx)
                    }
                },
            )))
        }
        let f = self.flat.clone().unwrap_or_default();
        if url.starts_with("http") {
            act = act.child(
                button("site", "its page", false, false, t).on_click(cx.listener(
                    move |s, _, _, cx| {
                        if let Err(e) = start("xdg-open", &[&url]) {
                            s.wrong(e, cx)
                        }
                    },
                )),
            )
        }
        div()
            .id("one")
            .size_full()
            .overflow_y_scroll()
            .px(px(24.))
            .pb(px(24.))
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .child(chip("one-back", "back", false, t).on_click(cx.listener(
                        |s, _, _, cx| {
                            s.one = None;
                            cx.notify()
                        },
                    ))),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(20.))
                    .child(face)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(bold(p.title.clone(), 23.))
                            .child(div().text_color(t.muted).child(p.about.clone())),
                    )
                    .child(act),
            )
            .when(!p.words.is_empty(), |d| {
                d.child(
                    card(t)
                        .flex_none()
                        .p(px(18.))
                        .text_size(px(13.5))
                        .line_height(px(21.))
                        .child(p.words.clone()),
                )
            })
            .child(
                card(t)
                    .flex_none()
                    .p(px(18.))
                    .flex()
                    .flex_col()
                    .gap(px(9.))
                    .child(fact("package", p.name.clone()))
                    .when(!p.ver.is_empty(), |d| {
                        d.child(fact("version", p.ver.clone()))
                    })
                    .children(have.as_ref().map(|h| {
                        fact(
                            "installed",
                            format!(
                                "{}, {}",
                                h.ver,
                                if h.own {
                                    "by you"
                                } else {
                                    "for another program"
                                }
                            )
                            .trim_start_matches(", ")
                            .to_string(),
                        )
                    }))
                    .child(fact(
                        "from",
                        if flat {
                            "flathub".into()
                        } else {
                            p.repo.clone()
                        },
                    ))
                    .when(flat, |d| {
                        d.child(fact(
                            "packed by",
                            if p.sure {
                                "its makers, flathub checked it"
                            } else {
                                "somebody else than its makers"
                            }
                            .into(),
                        ))
                        .when(!f.load.is_empty(), |d| {
                            d.child(fact("to download", f.load.clone()))
                                .child(fact("on the disk", f.room.clone()))
                                .child(fact(
                                    "base",
                                    format!(
                                        "{}{}",
                                        f.base.split('/').next().unwrap_or(""),
                                        if f.there {
                                            ", it is here"
                                        } else {
                                            ", comes along"
                                        }
                                    ),
                                ))
                        })
                    })
                    .when(p.size > 0, |d| {
                        d.child(fact("on the disk", size_text(p.size)))
                    })
                    .when(p.votes > 0, |d| d.child(fact("votes", p.votes.to_string()))),
            )
            .when(have.is_some() && !self.old.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(label("go back to an older one", t).text_color(t.accent))
                        .child(
                            card(t).flex().flex_col().children(
                                self.old.clone().into_iter().enumerate().take(8).map(
                                    |(i, (v, f))| {
                                        let n = back.clone();
                                        div()
                                            .h(px(48.))
                                            .px(px(16.))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(v.clone())
                                            .child(
                                                button(("old", i), "take it", false, false, t)
                                                    .on_click(cx.listener(move |s, _, _, cx| {
                                                        let (n, f, v) = (
                                                            n.clone(),
                                                            f.display().to_string(),
                                                            v.clone(),
                                                        );
                                                        s.ask(
                                                            &format!("{n}: back to {v}?"),
                                                            "The next update of the system brings \
                the new one again. Programs that need \
                the new version may stop working until \
                then.",
                                                            "go back",
                                                            true,
                                                            move |s, _, cx| {
                                                                s.work(
                                                                    format!("{n} {v}"),
                                                                    "pkexec",
                                                                    [
                                                                        "pacman",
                                                                        "-U",
                                                                        "--noconfirm",
                                                                        "--",
                                                                        &f,
                                                                    ]
                                                                    .map(String::from)
                                                                    .into(),
                                                                    cx,
                                                                )
                                                            },
                                                            cx,
                                                        )
                                                    })),
                                            )
                                    },
                                ),
                            ),
                        ),
                )
            })
            .into_any_element()
    }
}

fn news_file() -> PathBuf {
    Updates::find().news
}
/// the shell of the dotfiles has a page of updates, and a button there that leads here
fn has_hub() -> bool {
    static H: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *H.get_or_init(|| which("shell-panel").is_some())
}

impl Render for Store {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = begin(self, window, cx);
        let wide = f32::from(window.viewport_size().width);
        let quiet = self.find.read(cx).text().trim().is_empty();
        let main = if let Some(p) = self.one.clone() {
            self.one_view(p, &t, cx)
        } else if self.tab == 2 {
            self.news_view(&t, cx)
        } else {
            let cats = (self.tab == 0).then(|| {
                div()
                    .flex_none()
                    .px(px(18.))
                    .pb(px(12.))
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .gap(px(7.))
                            .when(quiet, |d| {
                                d.children(
                                    std::iter::once("chosen")
                                        .chain(CATS.iter().map(|c| c.0))
                                        .enumerate()
                                        .map(|(i, n)| {
                                            chip(("cat", i), n, self.cat == i, &t).on_click(
                                                cx.listener(move |s, _, _, cx| {
                                                    s.cat = i;
                                                    s.sift(cx)
                                                }),
                                            )
                                        }),
                                )
                            })
                            .when(!quiet, |d| {
                                d.child(
                                    soft(plural(self.shown.len() + self.aur.len(), "program"), &t)
                                        .h(px(27.))
                                        .flex()
                                        .items_center(),
                                )
                            }),
                    )
                    .child(div().flex_none().mt(px(-4.)).child(tabs(
                        "from",
                        &["all", "packages", "flatpak"],
                        self.from,
                        74.,
                        &t,
                        cx,
                        |s, i, _, cx| {
                            s.from = i;
                            s.sift(cx)
                        },
                    )))
            });
            div()
                .size_full()
                .flex()
                .flex_col()
                .children(cats)
                .child(self.list(wide, &t, cx))
                .into_any_element()
        };
        let job = self.job.as_ref().map(|j| {
            let c = match j.over {
                None => t.accent,
                Some(true) => t.hue(140.),
                Some(false) => t.danger,
            };
            div().flex_none().px(px(18.)).pb(px(12.)).child(
                card(&t)
                    .h(px(48.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(icon(
                        match j.over {
                            None => "download",
                            Some(true) => "check",
                            Some(false) => "alert-triangle",
                        },
                        18.,
                        c,
                    ))
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(j.what.clone()),
                    )
                    .child(
                        one(j.lines.last().cloned().unwrap_or_default())
                            .flex_1()
                            .text_size(px(12.))
                            .text_color(t.muted),
                    )
                    .child(
                        chip("words", "all it said", self.log, &t).on_click(cx.listener(
                            |s, _, _, cx| {
                                s.log = !s.log;
                                cx.notify()
                            },
                        )),
                    )
                    .when(j.over.is_some(), |d| {
                        d.child(round("job-x", "x", 28., false, &t).on_click(cx.listener(
                            |s, _, _, cx| {
                                s.job = None;
                                s.log = false;
                                cx.notify()
                            },
                        )))
                    }),
            )
        });
        let log = self.job.as_ref().filter(|_| self.log).map(|j| {
            div()
                .absolute()
                .left(px(18.))
                .right(px(18.))
                .bottom(px(70.))
                .h(px(260.))
                .child(
                    sheet(&t).size_full().p(px(14.)).child(
                        div()
                            .id("log")
                            .size_full()
                            .overflow_y_scroll()
                            .font_family(coral::theme::mono_font())
                            .text_size(px(11.5))
                            .children(
                                j.lines
                                    .iter()
                                    .rev()
                                    .take(400)
                                    .map(|l| div().child(l.clone())),
                            ),
                    ),
                )
        });
        let body = div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .child(div().flex_1().min_h_0().child(main))
            .children(job)
            .children(log);
        let back = has_hub().then(|| {
            chip("hub", "hub", false, &t)
                .child(icon("arrow-up-right", 13., t.muted))
                .on_click(cx.listener(|s, _, _, cx| s.back_to_hub(cx)))
                .into_any_element()
        });
        let mut head: Vec<AnyElement> = back.into_iter().collect();
        head.extend([
            space(),
            tabs("tab", &TABS, self.tab, 88., &t, cx, |s, i, _, cx| {
                s.go(i, cx)
            })
            .into_any_element(),
            space(),
            div()
                .w(px(230.))
                .child(
                    field(&t)
                        .h(px(34.))
                        .child(icon("search", 15., t.muted))
                        .child(self.find.clone()),
                )
                .into_any_element(),
        ]);
        frame(self, Self::TITLE, head, body, window, &t, cx)
    }
}

#[cfg(test)]
impl Store {
    pub fn names(&self) -> Vec<String> {
        self.shown.iter().map(|p| p.name.clone()).collect()
    }
    pub fn is_ready(&self) -> bool {
        self.ready
    }
    pub fn first(&mut self, cx: &mut Context<Self>) {
        let p = self.shown[0].clone();
        self.show(p, cx)
    }
    pub fn known(&self) -> bool {
        !self.needs.is_empty() || self.flat.as_ref().is_some_and(|f| !f.load.is_empty())
    }
    pub fn state(&self) -> (usize, usize, Option<String>) {
        (
            self.tab,
            self.from,
            self.one.as_ref().map(|p| p.name.clone()),
        )
    }
    pub fn has(&self, n: &str) -> bool {
        !self.busy() && self.all.have.contains_key(n)
    }
    pub fn idle(&self) -> bool {
        !self.busy()
    }
    pub fn wish(&mut self, w: Want, cx: &mut Context<Self>) {
        self.take(w, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    #[test]
    fn lists() {
        let v = catalog(
            "<components><component type=\"desktop-application\"><name>Ab</name><name xml:lang=\"fr\">No</name><summary>Does</summary><description><p>One.</p><p>Two.</p></description><pkgname>ab</pkgname><icon type=\"cached\" width=\"48\" height=\"48\">x.jxl</icon><icon type=\"cached\" width=\"64\" height=\"64\">ab.jxl</icon><categories><category>Game</category></categories></component><component type=\"addon\"><pkgname>z</pkgname></component>",
            Path::new("/i"),
        );
        assert_eq!(
            (
                v.len(),
                v[0].0.as_str(),
                v[0].1.title.as_str(),
                v[0].1.words.as_str()
            ),
            (1, "ab", "Ab", "One.\n\nTwo.")
        );
        assert_eq!(
            (v[0].1.icon.clone(), v[0].1.cats.clone()),
            (Some("/i/64x64/ab.jxl".into()), vec!["Game".to_string()])
        );
        assert_eq!(
            kept("lib32-gtk3-1:3.24-2-x86_64_v3.pkg.tar.zst"),
            Some(("lib32-gtk3".into(), "1:3.24-2".into()))
        );
        assert_eq!(
            (kept("a-1-1-any.pkg.tar.zst.sig"), kept("x.txt")),
            (None, None)
        );
        assert_eq!(
            aur("{\"results\":[{\"Name\":\"a\",\"NumVotes\":1},{\"Name\":\"b\",\"NumVotes\":9}]}")
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>(),
            ["b", "a"]
        );
        let v = catalog(
            "<component date_eol=\"x\" type=\"desktop-application\"><id>org.a.B.desktop</id><name>B &amp; C</name><url type=\"homepage\">https://b</url><icon height=\"128\" type=\"cached\" width=\"128\">b.png</icon><icon height=\"128\" scale=\"2\" type=\"cached\" width=\"128\">no.png</icon><releases><release timestamp=\"1\" version=\"2.1\"><description/></release><release version=\"2.0\"/></releases><custom><value key=\"flathub::verification::verified\">true</value></custom><bundle type=\"flatpak\" runtime=\"x\">app/org.a.B/x86_64/stable</bundle></component>",
            Path::new("/i"),
        );
        let p = &v[0].1;
        assert_eq!(
            (
                p.name.as_str(),
                p.title.as_str(),
                p.repo.as_str(),
                p.ver.as_str(),
                p.url.as_str(),
                p.sure,
                p.icon.clone()
            ),
            (
                "org.a.B",
                "B & C",
                "flatpak",
                "2.1",
                "https://b",
                true,
                Some("/i/128x128/b.png".into())
            )
        );
        assert!(
            score(p, "org").is_none()
                && score(p, "b & c").unwrap() > 200
                && score(p, "org.a.b").unwrap() > 200
        );
        let f = flats("org.a.B\t1.2\tuser\norg.c.D\t\tsystem\n\n");
        assert_eq!(
            (
                f.len(),
                f[0].1.ver.as_str(),
                f[0].1.mine,
                f[1].1.ver.as_str(),
                f[1].1.mine
            ),
            (2, "1.2", true, "", false)
        );
        assert_eq!(
            (
                told_line(
                    " Download Size: 1.5 MB\n  Runtime: a/b/c\n",
                    "Download Size"
                ),
                told_line("", "Runtime")
            ),
            ("1.5 MB", "")
        );
        let a = |v: &[&str]| want(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(
            a(&["--tab", "updates"]),
            Want {
                tab: Some(2),
                ..Want::default()
            }
        );
        assert_eq!(
            a(&["--flatpak", "--show", "org.a.B", "vlc"]),
            Want {
                flat: true,
                show: Some("org.a.B".into()),
                find: Some("vlc".into()),
                ..Want::default()
            }
        );
        assert_eq!(
            a(&["--kind", "games"]),
            Want {
                kind: Some(5),
                ..Want::default()
            }
        );
        assert_eq!(
            rows("extra\tvlc\t3-1\t99\thttp://x\tplays\tmore")[0].about,
            "plays\tmore"
        );
    }
}
