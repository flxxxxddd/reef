//! disks: what takes the room, what can go, the disks themselves and the snapshots
use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use coral::input::{Input, InputEvent};
use coral::kit::*;
use coral::menu::MenuItem;
use coral::model::{Kind, home, plural, size_text, tilde};
use coral::motion::{self, glide, glide_from, key};
use coral::theme::{Theme, mix};
use coral::trash;
use coral::win::*;
use gpui::prelude::*;
use gpui::*;
use serde_json::Value;

#[derive(Debug, Default)]
pub struct Node {
    pub name: String,
    pub size: u64,
    pub dir: bool,
    pub files: u64,
    pub kids: Vec<Node>,
}

#[derive(Default)]
pub struct Look {
    skip: HashSet<PathBuf>,
    seen: Mutex<HashSet<(u64, u64)>>,
    pub bytes: AtomicU64,
    pub files: AtomicU64,
    pub stop: AtomicBool,
    busy: AtomicUsize,
}

/// other disks below this one are not a part of it
fn others(root: &Path) -> HashSet<PathBuf> {
    let m = trash::mounts();
    let own = m
        .iter()
        .filter(|x| root.starts_with(&x.0))
        .max_by_key(|x| x.0.components().count())
        .map(|x| x.1.clone())
        .unwrap_or_default();
    m.into_iter()
        .filter(|x| x.1 != own || !x.1.starts_with('/'))
        .map(|x| x.0)
        .filter(|p| p != root)
        .collect()
}

pub fn weigh(root: &Path, l: &Look) -> Node {
    let mut n = walk(root, l);
    n.name = root.display().to_string();
    n
}

fn walk(dir: &Path, l: &Look) -> Node {
    const SMALL: u64 = 1 << 20;
    let mut me = Node {
        name: dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        dir: true,
        ..Node::default()
    };
    let (mut dirs, mut small, mut count) = (vec![], 0, 0);
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if l.stop.load(Relaxed) {
            return me;
        }
        let Ok(m) = e.metadata() else { continue };
        if m.is_dir() {
            let p = e.path();
            if !l.skip.contains(&p) {
                dirs.push(p)
            }
            me.size += m.blocks() * 512;
            continue;
        }
        // one file with two names takes its room once
        if m.nlink() > 1 && !l.seen.lock().unwrap().insert((m.dev(), m.ino())) {
            continue;
        }
        let b = m.blocks() * 512;
        me.size += b;
        me.files += 1;
        l.bytes.fetch_add(b, Relaxed);
        l.files.fetch_add(1, Relaxed);
        if b >= SMALL {
            me.kids.push(Node {
                name: e.file_name().to_string_lossy().into_owned(),
                size: b,
                files: 1,
                ..Node::default()
            })
        } else {
            small += b;
            count += 1
        }
    }
    if count > 0 {
        me.kids.push(Node {
            name: String::new(),
            size: small,
            files: count,
            ..Node::default()
        })
    }
    let kids: Vec<Node> = std::thread::scope(|s| {
        let mut hands = vec![];
        let mut done = vec![];
        for d in dirs {
            if l.stop.load(Relaxed) {
                break;
            }
            if l.busy.load(Relaxed) < 8 {
                l.busy.fetch_add(1, Relaxed);
                hands.push(s.spawn(move || {
                    let n = walk(&d, l);
                    l.busy.fetch_sub(1, Relaxed);
                    n
                }))
            } else {
                done.push(walk(&d, l))
            }
        }
        done.extend(hands.into_iter().filter_map(|h| h.join().ok()));
        done
    });
    for k in kids {
        me.size += k.size;
        me.files += k.files;
        me.kids.push(k)
    }
    me.kids.sort_by_key(|k| std::cmp::Reverse(k.size));
    me
}

/// a map: rectangles as near to squares as they can be; the sizes come from the largest
pub fn squares(sizes: &[f64], area: [f32; 4]) -> Vec<[f32; 4]> {
    let [mut x, mut y, mut w, mut h] = area.map(|v| v as f64);
    let all: f64 = sizes.iter().sum();
    if all <= 0. || w <= 0. || h <= 0. {
        return vec![[0.; 4]; sizes.len()];
    }
    let v: Vec<f64> = sizes.iter().map(|s| s / all * w * h).collect();
    let mut out = Vec::with_capacity(v.len());
    let mut i = 0;
    while i < v.len() {
        let side = w.min(h).max(1e-9);
        let worst = |s: &[f64]| {
            let sum: f64 = s.iter().sum();
            let (a, b) = (s[0], s[s.len() - 1].max(1e-9));
            (side * side * a / (sum * sum).max(1e-9)).max(sum * sum / (side * side * b))
        };
        let mut j = i + 1;
        while j < v.len() && worst(&v[i..=j]) <= worst(&v[i..j]) {
            j += 1
        }
        let sum: f64 = v[i..j].iter().sum();
        let thick = (sum / side).min(w.max(h));
        let mut at = 0.;
        for a in &v[i..j] {
            let len = if thick > 0. { a / thick } else { 0. };
            out.push(
                if w >= h {
                    [x, y + at, thick, len]
                } else {
                    [x + at, y, len, thick]
                }
                .map(|v| v as f32),
            );
            at += len;
        }
        if w >= h {
            x += thick;
            w -= thick
        } else {
            y += thick;
            h -= thick
        }
        i = j;
    }
    out
}

/// folders that are made anew when they are missed
pub fn made(n: &Node, at: &Path, out: &mut Vec<(PathBuf, u64, &'static str)>) {
    let cargo = n.kids.iter().any(|k| k.name == "Cargo.toml") || at.join("Cargo.toml").is_file();
    for k in n.kids.iter().filter(|k| k.dir) {
        let p = at.join(&k.name);
        if k.name == "node_modules" {
            out.push((
                p,
                k.size,
                "packages of javascript, npm install brings them back",
            ))
        } else if k.name == "target" && cargo {
            out.push((p, k.size, "built by cargo, the next build makes it again"))
        } else if k.name != ".cache" && k.size > 20 << 20 {
            made(k, &p, out)
        }
    }
}

/// what each kind is good for
pub const KINDS: [(&str, &str); 7] = [
    (
        "exfat",
        "sticks and cards: every computer, camera and tv reads it",
    ),
    ("vfat", "very old devices; no file can be larger than 4 GB"),
    ("ntfs", "disks that windows uses too"),
    ("ext4", "linux, the plain and proven one"),
    (
        "btrfs",
        "linux, with snapshots and compression, as the system here",
    ),
    ("xfs", "linux, for very large files"),
    ("f2fs", "linux, for sticks and cards that are written a lot"),
];

/// a disk or a part of it that is about to be made anew. `word` has to be the name of it, typed by hand
struct Form {
    order: Value,
    short: String,
    title: String,
    disk: String,
    now: String,
    kinds: Vec<String>,
    kind: usize,
    label: Entity<Input>,
    word: Entity<Input>,
    _subs: Vec<Subscription>,
}

pub struct Disks {
    core: Core<Disks>,
    tab: usize,
    root: PathBuf,
    tree: Option<Node>,
    builds: Vec<(PathBuf, u64, &'static str)>,
    at: Vec<String>,
    look: Arc<Look>,
    reading: bool,
    map: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    got: Value,
    orphans: Vec<String>,
    busy: Option<String>,
    snaps: Option<Vec<(String, Vec<Value>)>>,
    form: Option<Form>,
}

impl Win for Disks {
    const TITLE: &'static str = "ballast";
    const ICON: &'static str = "database";
    fn core(&mut self) -> &mut Core<Self> {
        &mut self.core
    }
    fn may_close(&mut self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        if self
            .busy
            .as_ref()
            .is_some_and(|b| b.starts_with("formatting"))
        {
            self.say("a disk is still being formatted", "database", cx);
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
        if self.form.is_some() {
            if k == "escape" {
                self.leave(w, cx)
            }
            return k == "escape" || !typing && !m.control;
        }
        if typing {
            return false;
        }
        match k {
            "backspace" | "left" if self.tab == 0 && !self.at.is_empty() => {
                self.at.pop();
            }
            "1" | "2" | "3" | "4" => self.go(k.parse::<usize>().unwrap() - 1, cx),
            "r" | "f5" if !m.control || k == "r" => self.again(cx),
            _ => return false,
        }
        cx.notify();
        true
    }
}

impl Drop for Disks {
    fn drop(&mut self) {
        self.look.stop.store(true, Relaxed)
    }
}

impl Disks {
    pub fn new(at: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Disks {
        let mut s = Disks {
            core: Core::new(window, cx),
            tab: 0,
            root: at.filter(|p| p.is_dir()).unwrap_or_else(home),
            tree: None,
            builds: Vec::new(),
            at: vec![],
            look: Arc::default(),
            reading: false,
            map: Default::default(),
            got: Value::Null,
            orphans: vec![],
            busy: None,
            snaps: None,
            form: None,
        };
        s.scan(cx);
        s.ask_system(cx);
        s
    }

    fn scan(&mut self, cx: &mut Context<Self>) {
        self.look.stop.store(true, Relaxed);
        let l = Arc::new(Look {
            skip: others(&self.root),
            ..Look::default()
        });
        self.look = l.clone();
        self.reading = true;
        let previous = self.tree.take();
        self.builds.clear();
        let progress = l.clone();
        let root = self.root.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                if !this
                    .update(cx, |s, cx| {
                        if !s.reading || !Arc::ptr_eq(&s.look, &progress) {
                            return false;
                        }
                        if s.tab == 0 {
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
        later(
            cx,
            move || {
                // Drop the previous tree and inspect build folders off the UI thread.
                drop(previous);
                let n = weigh(&root, &l);
                let mut builds = Vec::new();
                if !l.stop.load(Relaxed) {
                    made(&n, &root, &mut builds);
                    builds.sort_by_key(|x| std::cmp::Reverse(x.1));
                }
                (n, builds, l)
            },
            |s, (n, builds, l), _| {
                if Arc::ptr_eq(&s.look, &l) {
                    s.reading = false;
                    s.builds = builds;
                    s.tree = Some(n)
                }
            },
        );
    }

    fn ask_system(&mut self, cx: &mut Context<Self>) {
        // the tests bring their own disks and never see the real ones
        if cfg!(test) && std::env::var_os("REEF_STORAGE_ONLY").is_none() {
            return;
        }
        later(
            cx,
            || {
                (
                    anchor::read("storage"),
                    told_by("pacman", &["-Qdtq"], "").unwrap_or_default(),
                )
            },
            |s, (v, o), cx| {
                match v {
                    Ok(v) => s.got = v,
                    Err(e) => s.wrong(e, cx),
                }
                s.orphans = o.lines().map(str::to_string).collect()
            },
        );
    }

    fn again(&mut self, cx: &mut Context<Self>) {
        match self.tab {
            0 | 1 => {
                self.scan(cx);
                self.ask_system(cx)
            }
            2 => self.ask_system(cx),
            _ => self.read_snaps(cx),
        }
    }
    fn go(&mut self, i: usize, cx: &mut Context<Self>) {
        self.tab = i;
        if i == 2 {
            self.ask_system(cx)
        }
        cx.notify()
    }

    /// a change of the system, one at a time
    fn order(
        &mut self,
        what: &str,
        act: impl FnOnce() -> Result<(), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(what.into());
        let what = what.to_string();
        cx.notify();
        later(cx, act, move |s, r, cx| {
            s.busy = None;
            match r {
                Ok(()) => s.say(format!("{what}: done"), "check", cx),
                Err(e) => s.wrong(e, cx),
            }
            s.ask_system(cx);
            if s.tab == 3 && s.snaps.is_some() {
                s.read_snaps(cx)
            }
        });
    }
    fn system(&mut self, what: &str, order: Value, cx: &mut Context<Self>) {
        self.order(what, move || anchor::order(&order), cx)
    }
    /// a program that asks for the password of the administrator
    fn admin(&mut self, what: &str, args: Vec<String>, cx: &mut Context<Self>) {
        self.order(
            what,
            move || {
                told_by(
                    "pkexec",
                    &args.iter().map(String::as_str).collect::<Vec<_>>(),
                    "",
                )
                .map(|_| ())
            },
            cx,
        )
    }

    fn here(&self) -> Option<&Node> {
        let mut n: &Node = self.tree.as_ref()?;
        for x in &self.at {
            n = n.kids.iter().find(|k| &k.name == x)?
        }
        Some(n)
    }
    fn path(&self) -> PathBuf {
        self.at.iter().fold(self.root.clone(), |p, x| p.join(x))
    }

    /// it is gone from the disk: the numbers above it follow
    fn forget(&mut self, p: &Path) {
        let Some(t) = &mut self.tree else { return };
        let Ok(rel) = p.strip_prefix(&self.root) else {
            return;
        };
        let way: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        fn cut(n: &mut Node, way: &[String]) -> (u64, u64) {
            let Some(i) = n.kids.iter().position(|k| k.name == way[0]) else {
                return (0, 0);
            };
            let (b, f) = if way.len() == 1 {
                let k = n.kids.remove(i);
                (k.size, k.files)
            } else {
                cut(&mut n.kids[i], &way[1..])
            };
            n.size = n.size.saturating_sub(b);
            n.files = n.files.saturating_sub(f);
            (b, f)
        }
        if !way.is_empty() {
            let (bytes, _) = cut(t, &way);
            self.builds.retain(|(dir, _, _)| !dir.starts_with(p));
            for (dir, size, _) in &mut self.builds {
                if p.starts_with(dir) {
                    *size = size.saturating_sub(bytes);
                }
            }
            self.builds.sort_by_key(|x| std::cmp::Reverse(x.1));
        }
    }

    fn throw(&mut self, p: PathBuf, cx: &mut Context<Self>) {
        let q = p.clone();
        later(
            cx,
            move || trash::trash(&q).map_err(|e| e.to_string()),
            move |s, r, cx| match r {
                Ok(_) => {
                    s.forget(&p);
                    s.say(
                        "it is in the trash, the room comes when that is emptied",
                        "trash",
                        cx,
                    )
                }
                Err(e) => s.wrong(e, cx),
            },
        );
    }

    /// for good: only what is made anew by itself
    fn wipe(&mut self, p: PathBuf, cx: &mut Context<Self>) {
        self.ask(
            &format!("delete {}?", tilde(&p)),
            "It does not go to the trash. Close the \
                program that uses it first, it makes \
                the folder anew.",
            "delete",
            true,
            move |s, _, cx| {
                let (p, q) = (p.clone(), p.clone());
                s.busy = Some("deleting".into());
                later(
                    cx,
                    move || std::fs::remove_dir_all(&q).map_err(|e| e.to_string()),
                    move |s, r, cx| {
                        s.busy = None;
                        match r {
                            Ok(()) => {
                                s.forget(&p);
                                s.say("deleted", "check", cx)
                            }
                            Err(e) => {
                                s.wrong(e, cx);
                                s.scan(cx)
                            }
                        }
                    },
                );
            },
            cx,
        );
    }

    fn row_menu(&mut self, p: PathBuf, at: Point<Pixels>, w: &mut Window, cx: &mut Context<Self>) {
        let (a, b) = (p.clone(), p.clone());
        self.popup(
            at,
            vec![
                MenuItem::act(
                    "show in files",
                    "folder-open",
                    "",
                    move |s: &mut Self, _, cx| {
                        if let Err(e) = coral::desktop::show(&a) {
                            s.wrong(e, cx)
                        }
                    },
                ),
                MenuItem::Line,
                MenuItem::act("to the trash", "trash", "", move |s: &mut Self, _, cx| {
                    let p = b.clone();
                    s.ask(
                        &format!(
                            "move “{}” to the trash?",
                            p.file_name().unwrap_or_default().to_string_lossy()
                        ),
                        &tilde(&p),
                        "to the trash",
                        false,
                        move |s, _, cx| s.throw(p.clone(), cx),
                        cx,
                    )
                }),
            ],
            w,
            cx,
        );
    }

    // ─── formatting ───

    fn format(
        &mut self,
        d: &Value,
        p: Option<&Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
        let it = p.unwrap_or(d);
        let kinds: Vec<String> = KINDS
            .iter()
            .map(|k| k.0.to_string())
            .filter(|k| {
                self.got["formats"]
                    .as_array()
                    .is_some_and(|f| f.iter().any(|x| x == k.as_str()))
            })
            .collect();
        if kinds.is_empty() {
            self.wrong("udisks can't format anything here", cx);
            return;
        }
        let path = s(it, "path");
        let short = path.trim_start_matches("/dev/").to_string();
        let size = it["size"].as_u64().unwrap_or(0);
        let now = match p {
            Some(p) => {
                let (n, t) = (s(p, "name"), s(p, "type"));
                [
                    if n == short {
                        String::new()
                    } else {
                        format!("“{n}”")
                    },
                    t,
                ]
                .into_iter()
                .filter(|x| !x.is_empty())
                .collect::<Vec<_>>()
                .join(", ")
            }
            None => d["parts"]
                .as_array()
                .filter(|v| !v.is_empty())
                .map(|v| {
                    format!(
                        "{}: {}",
                        plural(v.len(), "partition"),
                        v.iter()
                            .map(|p| s(p, "name"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                })
                .unwrap_or_default(),
        };
        let want = if d["out"] == true { "exfat" } else { "ext4" };
        let kind = kinds.iter().position(|k| k == want).unwrap_or(0);
        let label = cx.new(|cx| Input::new("", "a name for it, if you like", window, cx));
        let word = cx.new(|cx| Input::new("", &short, window, cx));
        // enter works only where the name of the disk is typed, a held key can't go through both
        let subs = vec![
            cx.subscribe_in(&label, window, |s, _, e, w, cx| match e {
                InputEvent::Cancel => s.leave(w, cx),
                InputEvent::Submit | InputEvent::Tab(_) => {
                    if let Some(f) = &s.form {
                        let f = f.word.read(cx).focus.clone();
                        w.focus(&f, cx)
                    }
                }
                _ => cx.notify(),
            }),
            cx.subscribe_in(&word, window, |s, _, e, w, cx| match e {
                InputEvent::Cancel => s.leave(w, cx),
                InputEvent::Submit => s.erase(w, cx),
                InputEvent::Tab(_) => {
                    if let Some(f) = &s.form {
                        let f = f.label.read(cx).focus.clone();
                        w.focus(&f, cx)
                    }
                }
                _ => cx.notify(),
            }),
        ];
        let f = label.read(cx).focus.clone();
        window.focus(&f, cx);
        self.form = Some(Form {
            order: serde_json::json!({ "do": "format", "path": path, "disk": d["path"], "size": size, "serial": d["serial"], "name": d["name"], "whole": p.is_none() }),
            title: format!("format {short}, {}?", size_text(size)),
            disk: format!(
                "{}, {}{}",
                s(d, "name"),
                if p.is_some() {
                    "a part of "
                } else {
                    "the whole "
                },
                size_text(d["size"].as_u64().unwrap_or(0))
            ),
            short,
            now,
            kinds,
            kind,
            label,
            word,
            _subs: subs,
        });
        cx.notify();
    }

    fn leave(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.form = None;
        let f = self.core.focus.clone();
        w.focus(&f, cx);
        cx.notify()
    }

    fn erase(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &self.form else { return };
        if self.busy.is_some() || f.word.read(cx).text().trim() != f.short {
            return;
        }
        let mut o = f.order.clone();
        o["fs"] = f.kinds[f.kind].clone().into();
        o["label"] = f.label.read(cx).text().trim().into();
        let what = format!("formatting {}", f.short);
        self.leave(w, cx);
        self.system(&what, o, cx);
    }

    fn form_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.form.as_ref()?;
        let ready = f.word.read(cx).text().trim() == f.short;
        let about = KINDS
            .iter()
            .find(|k| k.0 == f.kinds[f.kind])
            .map(|k| k.1)
            .unwrap_or("");
        let fact = |k: &str, v: String| {
            div()
                .flex()
                .gap(px(14.))
                .child(soft(k.to_string(), t).w(px(56.)).flex_none())
                .child(one(v).flex_1())
        };
        let d = sheet(t)
            .w(px(470.))
            .max_w(relative(0.94))
            .p(px(22.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(11.))
                    .child(icon("alert-triangle", 21., t.danger))
                    .child(bold(f.title.clone(), 17.)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(fact("disk", f.disk.clone()))
                    .child(fact(
                        "now",
                        if f.now.is_empty() {
                            "nothing that is known".into()
                        } else {
                            f.now.clone()
                        },
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label("kind", t))
                    .child(div().flex().flex_wrap().gap(px(6.)).children(
                        f.kinds.iter().enumerate().map(|(i, k)| {
                            chip(
                                SharedString::from(format!("fs-{k}")),
                                if k == "vfat" { "fat32" } else { k },
                                i == f.kind,
                                t,
                            )
                            .on_click(cx.listener(
                                move |s, _, _, cx| {
                                    if let Some(f) = &mut s.form {
                                        f.kind = i
                                    }
                                    cx.notify()
                                },
                            ))
                        }),
                    ))
                    .child(soft(about, t)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label("name", t))
                    .child(field(t).child(f.label.clone())),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .line_height(px(18.))
                            .text_color(t.danger)
                            .child(format!(
                                "everything on it goes for good, no \
                trash keeps it. type {} to go on",
                                f.short
                            )),
                    )
                    .child(
                        field(t)
                            .border_color(if ready { t.danger } else { t.line })
                            .child(f.word.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        button("format-no", "cancel", false, false, t)
                            .on_click(cx.listener(|s, _, w, cx| s.leave(w, cx))),
                    )
                    .child(
                        button("format-yes", "erase and format", true, true, t)
                            .when(!ready, |d| d.opacity(0.35))
                            .on_click(cx.listener(|s, _, w, cx| s.erase(w, cx))),
                    ),
            );
        Some(
            div()
                .id("format")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .bg(t.bg.alpha(0.5))
                .flex()
                .items_center()
                .justify_center()
                .child(rise("format-sheet", div().child(d), 340, t))
                .into_any_element(),
        )
    }

    fn read_snaps(&mut self, cx: &mut Context<Self>) {
        self.busy = Some("reading".into());
        later(
            cx,
            || {
                told_by(
                    "pkexec",
                    &[
                        "sh",
                        "-c",
                        "for c in $(snapper --jsonout list-configs | tr -d ' \"' | sed -n 's/^config:\\([A-Za-z0-9_-]*\\),*$/\\1/p'); do printf '%s\\t' \"$c\"; snapper --jsonout -c \"$c\" list | tr -d '\\n'; echo; done",
                    ],
                    "",
                )
            },
            |s, r, cx| {
                s.busy = None;
                match r {
                    Ok(t) => s.snaps = Some(snaps(&t)),
                    Err(e) => s.wrong(e, cx),
                }
            },
        );
    }

    #[cfg(test)]
    pub fn disks_for_test(&mut self, v: Value) {
        self.got = v;
        self.tab = 2
    }
    #[cfg(test)]
    pub fn form_for_test(&self, cx: &App) -> Option<(bool, String, String)> {
        self.form.as_ref().map(|f| {
            (
                f.word.read(cx).text().trim() == f.short,
                f.kinds[f.kind].clone(),
                f.title.clone(),
            )
        })
    }
    #[cfg(test)]
    pub fn got_for_test(&self) -> Value {
        self.got.clone()
    }
    #[cfg(test)]
    pub fn busy_for_test(&self) -> Option<String> {
        self.busy.clone()
    }
    #[cfg(test)]
    pub fn known(&self) -> Option<u64> {
        self.tree.as_ref().map(|t| t.size)
    }
    #[cfg(test)]
    pub fn where_now(&self) -> PathBuf {
        self.path()
    }
    #[cfg(test)]
    pub fn throw_for_test(&mut self, p: PathBuf, cx: &mut Context<Self>) {
        self.throw(p, cx)
    }

    // ─── drawing ───

    fn space_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        if self.reading || self.tree.is_none() {
            let turn = (std::time::Instant::now()
                .duration_since(*START.get_or_init(std::time::Instant::now))
                .as_millis()
                % 1400) as f32
                / 1400.
                * 360.;
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.))
                .child(icon_as("refresh", 40., t.accent, 1., turn))
                .child(bold(size_text(self.look.bytes.load(Relaxed)), 24.))
                .child(soft(
                    format!(
                        "{} in {}",
                        plural(self.look.files.load(Relaxed) as usize, "file"),
                        tilde(&self.root)
                    ),
                    t,
                ))
                .into_any_element();
        }
        let path = self.path();
        let Some(n) = self.here() else {
            self.at.clear();
            return div().into_any_element();
        };
        let shown: Vec<&Node> = n.kids.iter().filter(|k| k.size > 0).take(48).collect();
        let rest = n.size.saturating_sub(shown.iter().map(|k| k.size).sum());
        let hue = |i: usize, k: &Node| {
            if k.dir {
                t.hue((210. + i as f32 * 41.) % 360.)
            } else {
                Kind::of(&k.name, 0)
                    .hue()
                    .map(|h| t.hue(h))
                    .unwrap_or(t.muted)
            }
        };
        let name = |k: &Node| {
            if k.name.is_empty() {
                plural(k.files as usize, "small file")
            } else {
                k.name.clone()
            }
        };
        let b = self.map.get();
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        let mut sizes: Vec<f64> = shown.iter().map(|k| k.size as f64).collect();
        if rest > n.size / 400 {
            sizes.push(rest as f64)
        }
        let rects = squares(&sizes, [0., 0., w, h]);
        let come = glide_from(key(("map", &path)), 0., 1., 360., 0.9);
        let set = self.map.clone();
        let tiles: Vec<AnyElement> = shown
            .iter()
            .enumerate()
            .map(|(i, k)| {
                let [x, y, rw, rh] = rects[i];
                let c = hue(i, k);
                let id = ElementId::Name(format!("tile-{}", k.name).into());
                let kk = key((&id, &path));
                // they grow out of the middle
                let (x, y, rw, rh) = (
                    glide(key((kk, "x")), x, 340., 0.),
                    glide(key((kk, "y")), y, 340., 0.),
                    glide(key((kk, "w")), rw, 340., 0.),
                    glide(key((kk, "h")), rh, 340., 0.),
                );
                let (x, y) = (
                    w / 2. + (x - w / 2.) * (0.86 + 0.14 * come),
                    h / 2. + (y - h / 2.) * (0.86 + 0.14 * come),
                );
                let inner: Vec<AnyElement> = if k.dir && rw > 80. && rh > 74. {
                    let v: Vec<&Node> = k
                        .kids
                        .iter()
                        .filter(|x| x.size > k.size / 60)
                        .take(14)
                        .collect();
                    squares(
                        &v.iter().map(|x| x.size as f64).collect::<Vec<_>>(),
                        [6., 44., rw - 16., rh - 54.],
                    )
                    .into_iter()
                    .map(|[x, y, w, h]| {
                        div()
                            .absolute()
                            .left(px(x + 1.))
                            .top(px(y + 1.))
                            .w(px((w - 2.).max(1.)))
                            .h(px((h - 2.).max(1.)))
                            .rounded(px(6f32.min(w / 4.)))
                            .bg(c.alpha(0.13))
                            .into_any_element()
                    })
                    .collect()
                } else {
                    vec![]
                };
                let (go, dir, p, real) = (
                    k.name.clone(),
                    k.dir,
                    path.join(&k.name),
                    !k.name.is_empty(),
                );
                warmed(div().id(id), kk)
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px((rw - 3.).max(1.)))
                    .h(px((rh - 3.).max(1.)))
                    .rounded(px(11f32.min(rw / 5.).min(rh / 5.)))
                    .overflow_hidden()
                    .bg(mix(c.alpha(0.2), c.alpha(0.36), motion::warm(kk)))
                    .opacity(come.clamp(0., 1.))
                    .when(dir, |d| d.cursor_pointer())
                    .children(inner)
                    .when(rw > 54. && rh > 26., |d| {
                        d.child(
                            div()
                                .relative()
                                .px(px(9.))
                                .pt(px(6.))
                                .flex()
                                .flex_col()
                                .child(
                                    one(name(k))
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD),
                                )
                                .when(rh > 42., |d| {
                                    d.child(
                                        soft(size_text(k.size), t)
                                            .text_size(px(11.))
                                            .whitespace_nowrap(),
                                    )
                                }),
                        )
                    })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if dir {
                            s.at.push(go.clone());
                            cx.notify()
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                            cx.stop_propagation();
                            if real {
                                s.row_menu(p.clone(), e.position, w, cx)
                            }
                        }),
                    )
                    .into_any_element()
            })
            .collect();
        let mut crumbs = div()
            .h(px(36.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .overflow_hidden();
        let base = self.root.clone();
        for i in 0..=self.at.len() {
            let on = i == self.at.len();
            let n = if i == 0 {
                if base == home() {
                    "home".into()
                } else if base == Path::new("/") {
                    "system".into()
                } else {
                    tilde(&base)
                }
            } else {
                self.at[i - 1].clone()
            };
            if i > 0 {
                crumbs = crumbs.child(icon("chevron-right", 12., t.muted.alpha(0.5)))
            }
            crumbs = crumbs.child(chip(("crumb", i), &n, on, t).on_click(cx.listener(
                move |s, _, _, cx| {
                    s.at.truncate(i);
                    cx.notify()
                },
            )));
        }
        let rows: Vec<AnyElement> = shown
            .iter()
            .enumerate()
            .map(|(i, k)| {
                let (go, dir, p, real) = (
                    k.name.clone(),
                    k.dir,
                    path.join(&k.name),
                    !k.name.is_empty(),
                );
                let id = ElementId::from(("size", i));
                let kk = key(&id);
                warmed(div().id(id).debug_selector(move || format!("size-{i}")), kk)
                    .flex_none()
                    .px(px(11.))
                    .py(px(7.))
                    .rounded(px(12.))
                    .bg(faint(t.control, motion::warm(kk)))
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .when(dir, |d| d.cursor_pointer())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(9.))
                            .child(icon(
                                if dir {
                                    "folder"
                                } else if real {
                                    Kind::of(&k.name, 0).icon()
                                } else {
                                    "dots"
                                },
                                15.,
                                hue(i, k),
                            ))
                            .child(one(name(k)).flex_1())
                            .child(soft(size_text(k.size), t).flex_none()),
                    )
                    .child(meter(
                        (&path, &k.name),
                        k.size as f32 / n.size.max(1) as f32,
                        hue(i, k),
                        t,
                    ))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if dir {
                            s.at.push(go.clone());
                            cx.notify()
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                            if real {
                                s.row_menu(p.clone(), e.position, w, cx)
                            }
                        }),
                    )
                    .into_any_element()
            })
            .collect();
        let roots = [("home", home()), ("whole system", PathBuf::from("/"))];
        div()
            .size_full()
            .px(px(14.))
            .pb(px(14.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(crumbs.flex_1().min_w_0())
                    .child(
                        soft(
                            format!(
                                "{}, {}",
                                size_text(n.size),
                                plural(n.files as usize, "file")
                            ),
                            t,
                        )
                        .flex_none(),
                    )
                    .children(roots.map(|(n, p)| {
                        let on = self.root == p;
                        chip(SharedString::from(format!("root-{n}")), n, on, t).on_click(
                            cx.listener(move |s, _, _, cx| {
                                if s.root != p {
                                    s.root = p.clone();
                                    s.at.clear();
                                    s.scan(cx)
                                }
                            }),
                        )
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .gap(px(12.))
                    .child(
                        card(t).w(px(290.)).flex_none().overflow_hidden().child(
                            div()
                                .id("sizes")
                                .size_full()
                                .overflow_y_scroll()
                                .p(px(6.))
                                .flex()
                                .flex_col()
                                .children(rows),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .relative()
                            .child(
                                canvas(
                                    move |b, w, _| {
                                        if set.get() != b {
                                            set.set(b);
                                            w.request_animation_frame()
                                        }
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .size_full(),
                            )
                            .children(tiles),
                    ),
            )
            .into_any_element()
    }

    fn clean_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let c = &self.got["clean"];
        let free = self.busy.is_none();
        let line = |ico: &str, a: String, b: String, size: String, act: AnyElement| {
            div()
                .min_h(px(56.))
                .px(px(16.))
                .py(px(8.))
                .flex()
                .items_center()
                .gap(px(13.))
                .child(icon(ico, 19., t.accent))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(one(a))
                        .child(soft(b, t).line_clamp(2)),
                )
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(size),
                )
                .child(act)
        };
        let mut sys = card(t).flex_none().flex().flex_col();
        for (k, ico, a, b) in [
            ("trash", "trash", "trash", "everything in it goes for good"),
            (
                "packages",
                "package",
                "old packages",
                "downloaded once; the last two of each stay",
            ),
            (
                "journal",
                "notes",
                "journal of the system",
                "old messages of programs",
            ),
            (
                "thumbnails",
                "photo",
                "small pictures",
                "made anew when a folder is opened",
            ),
        ] {
            let n = c[k].as_u64().unwrap_or(0);
            sys = sys.child(line(
                ico,
                a.into(),
                b.into(),
                size_text(n),
                button(
                    SharedString::from(format!("clean-{k}")),
                    "clean",
                    false,
                    false,
                    t,
                )
                .when(n == 0 || !free, |d| d.opacity(0.4))
                .on_click(cx.listener(move |s, _, _, cx| {
                    if n > 0 {
                        s.ask(
                            &format!("clean: {a}?"),
                            b,
                            "clean",
                            k == "trash",
                            move |s, _, cx| {
                                s.system(a, serde_json::json!({ "do": "clean", "what": k }), cx)
                            },
                            cx,
                        )
                    }
                }))
                .into_any_element(),
            ));
        }
        let o = self.orphans.clone();
        if !o.is_empty() {
            sys = sys.child(line(
                "package",
                "packages nobody needs".into(),
                o.join(", "),
                o.len().to_string(),
                button("clean-orphans", "remove", false, false, t)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        let o = o.clone();
                        s.ask(
                            "remove these packages?",
                            &o.join(", "),
                            "remove",
                            true,
                            move |s, _, cx| {
                                let mut a: Vec<String> = ["pacman", "-Rns", "--noconfirm", "--"]
                                    .map(String::from)
                                    .into();
                                a.extend(o.clone());
                                s.admin("removed", a, cx)
                            },
                            cx,
                        )
                    }))
                    .into_any_element(),
            ))
        }
        let caches: Vec<_> = self
            .tree
            .as_ref()
            .and_then(|n| n.kids.iter().find(|k| k.name == ".cache"))
            .into_iter()
            .flat_map(|k| &k.kids)
            .filter(|x| x.dir && x.size > 30 << 20)
            .map(|x| {
                (
                    self.root.join(".cache").join(&x.name),
                    x.size,
                    "cache of a program",
                )
            })
            .collect();
        let list = |title: &str, v: &[(PathBuf, u64, &'static str)], cx: &mut Context<Self>| {
            let sum: u64 = v.iter().map(|x| x.1).sum();
            (!v.is_empty()).then(|| {
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .px(px(6.))
                            .flex()
                            .justify_between()
                            .child(label(title, t).text_color(t.accent))
                            .child(label(&size_text(sum), t)),
                    )
                    .child(card(t).flex().flex_col().children(v.iter().take(30).map(
                        |(p, n, why)| {
                            let q = p.clone();
                            line(
                                "folder",
                                tilde(p),
                                (*why).into(),
                                size_text(*n),
                                button(
                                    SharedString::from(format!("wipe-{}", p.display())),
                                    "delete",
                                    false,
                                    false,
                                    t,
                                )
                                .when(!free, |d| d.opacity(0.4))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    if s.busy.is_none() {
                                        s.wipe(q.clone(), cx)
                                    }
                                }))
                                .into_any_element(),
                            )
                        },
                    )))
            })
        };
        let (a, b) = (
            list("made by builds", &self.builds, cx),
            list("caches of programs", &caches, cx),
        );
        div()
            .id("clean")
            .size_full()
            .overflow_y_scroll()
            .px(px(18.))
            .pb(px(18.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(sys)
            .when(self.reading, |d| {
                d.child(soft("looking through the home folder…", t).px(px(6.)))
            })
            .children(a)
            .children(b)
            .into_any_element()
    }

    fn part_row(&self, d: &Value, p: &Value, i: usize, t: &Theme, cx: &mut Context<Self>) -> Div {
        let free = self.busy.is_none();
        let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
        let (at, path, room, used) = (
            s(p, "at"),
            s(p, "path"),
            p["room"].as_u64().unwrap_or(0),
            p["used"].as_u64().unwrap_or(0),
        );
        let part = used as f32 / room.max(1) as f32;
        let words = if room > 0 {
            format!(
                "{} free of {}, {at}",
                size_text(room.saturating_sub(used)),
                size_text(room)
            )
        } else {
            [size_text(p["size"].as_u64().unwrap_or(0)), s(p, "type")]
                .into_iter()
                .filter(|x| !x.is_empty())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let (a2, open) = (at.clone(), at.starts_with('/'));
        div()
            .pl(px(39.))
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(one(s(p, "name")))
                            .child(one(words).text_size(px(12.)).text_color(t.muted)),
                    )
                    .when(open, |x| {
                        x.child(
                            round(
                                SharedString::from(format!("map-{path}")),
                                "layout-grid",
                                32.,
                                false,
                                t,
                            )
                            .on_click(cx.listener(
                                move |s, _, _, cx| {
                                    s.root = a2.clone().into();
                                    s.at.clear();
                                    s.tab = 0;
                                    s.scan(cx)
                                },
                            )),
                        )
                    })
                    .when(p["can"] == true && p["own"] != true, |x| {
                        let (path, on) = (path.clone(), at.is_empty());
                        x.child(
                            button(
                                SharedString::from(format!("mount-{path}")),
                                if on { "open" } else { "close" },
                                false,
                                false,
                                t,
                            )
                            .when(!free, |d| d.opacity(0.4))
                            .on_click(cx.listener(
                                move |s, _, _, cx| {
                                    s.system(
                                    if on { "opened" } else { "closed" },
                                    serde_json::json!({ "do": "mount", "path": path, "on": on }),
                                    cx,
                                )
                                },
                            )),
                        )
                    })
                    .when(s(p, "no").is_empty() && p["no"].is_string(), |x| {
                        let (d, p) = (d.clone(), p.clone());
                        x.child(
                            button(
                                SharedString::from(format!("format-{path}")),
                                "format",
                                false,
                                false,
                                t,
                            )
                            .when(!free, |d| d.opacity(0.4))
                            .on_click(cx.listener(
                                move |s, _, w, cx| {
                                    if s.busy.is_none() {
                                        s.format(&d, Some(&p), w, cx)
                                    }
                                },
                            )),
                        )
                    }),
            )
            .when(room > 0, |x| {
                x.child(meter(
                    (&path, i),
                    part,
                    if part > 0.92 { t.danger } else { t.accent },
                    t,
                ))
            })
    }

    fn disk_card(&self, d: &Value, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let free = self.busy.is_none();
        let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
        let state = s(d, "state");
        let mut about = vec![size_text(d["size"].as_u64().unwrap_or(0)), s(d, "bus")];
        if let Some(n) = d["heat"].as_i64().filter(|n| *n > 0) {
            about.push(format!("{n}°"))
        }
        if let Some(n) = d["hours"].as_i64().filter(|n| *n > 0) {
            about.push(format!("{} of work", plural((n / 24) as usize, "day")))
        }
        about.retain(|a| !a.is_empty());
        let disk = s(d, "path");
        let mut c = card(t)
            .flex_none()
            .p(px(18.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(13.))
                    .child(icon(
                        if d["out"] == true {
                            "device-usb"
                        } else {
                            "database"
                        },
                        26.,
                        t.accent,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                one(s(d, "name"))
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::BOLD),
                            )
                            .child(soft(about.join("  ·  "), t)),
                    )
                    .when(!state.is_empty(), |x| {
                        x.child(
                            div()
                                .text_size(px(12.))
                                .text_color(if state == "bad" {
                                    t.danger
                                } else {
                                    t.hue(140.)
                                })
                                .child(if state == "bad" {
                                    "about to fail, copy your files"
                                } else {
                                    "healthy"
                                }),
                        )
                    })
                    .when(d["out"] == true, |x| {
                        let p = disk.clone();
                        x.child(
                            button(
                                SharedString::from(format!("eject-{disk}")),
                                "take out",
                                true,
                                false,
                                t,
                            )
                            .on_click(cx.listener(
                                move |s, _, _, cx| {
                                    s.system(
                                        "it can be taken out",
                                        serde_json::json!({ "do": "eject", "path": p }),
                                        cx,
                                    )
                                },
                            )),
                        )
                    }),
            );
        if d["no"] == "" {
            let d2 = d.clone();
            c = c.child(
                div()
                    .pl(px(39.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        soft(
                            if d["parts"].as_array().is_none_or(|v| v.is_empty()) {
                                "there is nothing on it yet"
                            } else {
                                "the whole disk can be made anew, with \
                one partition"
                            },
                            t,
                        )
                        .flex_1(),
                    )
                    .child(
                        button(
                            SharedString::from(format!("whole-{disk}")),
                            "format all of it",
                            false,
                            false,
                            t,
                        )
                        .when(!free, |d| d.opacity(0.4))
                        .on_click(cx.listener(move |s, _, w, cx| {
                            if s.busy.is_none() {
                                s.format(&d2, None, w, cx)
                            }
                        })),
                    ),
            )
        }
        for (i, p) in d["parts"].as_array().into_iter().flatten().enumerate() {
            c = c.child(self.part_row(d, p, i, t, cx))
        }
        c.into_any_element()
    }

    fn disk_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let disks = self.got["disks"].as_array().cloned().unwrap_or_default();
        let v: Vec<AnyElement> = disks.iter().map(|d| self.disk_card(d, t, cx)).collect();
        div()
            .id("disks")
            .size_full()
            .overflow_y_scroll()
            .px(px(18.))
            .pb(px(18.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .when(v.is_empty(), |d| d.child(soft("looking…", t)))
            .children(v)
            .into_any_element()
    }

    fn snap_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(all) = self.snaps.clone() else {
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
                        .child(icon("history", 36., t.accent)),
                )
                .child(bold("the system as it was", 16.))
                .child(soft(
                    "snapper keeps them; only the administrator may look",
                    t,
                ))
                .child(
                    button(
                        "snaps",
                        if self.busy.is_some() {
                            "reading…"
                        } else {
                            "show"
                        },
                        true,
                        false,
                        t,
                    )
                    .on_click(cx.listener(|s, _, _, cx| {
                        if s.busy.is_none() {
                            s.read_snaps(cx)
                        }
                    })),
                )
                .into_any_element();
        };
        let mut d = div()
            .id("snaps")
            .size_full()
            .overflow_y_scroll()
            .px(px(18.))
            .pb(px(18.))
            .flex()
            .flex_col()
            .gap(px(14.));
        if Path::new("/usr/bin/limine-snapper-restore").exists() {
            d =
                d.child(
                    card(t)
                        .flex_none()
                        .p(px(14.))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(icon("arrow-back-up", 20., t.accent))
                        .child(
                            div()
                                .flex_1()
                                .child("bring the system back")
                                .child(soft("or choose a snapshot in the boot menu", t)),
                        )
                        .child(button("restore", "restore…", false, false, t).on_click(
                            cx.listener(|s, _, _, cx| {
                                if let Err(e) = start("gtk-launch", &["limine-snapper-restore"]) {
                                    s.wrong(e, cx)
                                }
                            }),
                        )),
                )
        }
        for (name, v) in all {
            let n2 = name.clone();
            d = d.child(
                div()
                    .flex_none()
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(label(&name, t).text_color(t.accent))
                    .child(
                        chip(
                            SharedString::from(format!("new-{name}")),
                            "make one now",
                            false,
                            t,
                        )
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.admin(
                                "the snapshot",
                                [
                                    "snapper", "-c", &n2, "create", "-c", "number", "-d", "by hand",
                                ]
                                .map(String::from)
                                .into(),
                                cx,
                            )
                        })),
                    ),
            );
            d = d.child(
                card(t).flex_none().flex().flex_col().children(
                    v.into_iter()
                        .rev()
                        .filter(|x| x["number"].as_u64() != Some(0))
                        .take(60)
                        .map(|x| {
                            let n = x["number"].as_u64().unwrap_or(0);
                            let words = x["description"]
                                .as_str()
                                .filter(|s| !s.is_empty())
                                .unwrap_or("no words")
                                .to_string();
                            let size = x["used-space"].as_u64().map(size_text).unwrap_or_default();
                            let name = name.clone();
                            div()
                                .h(px(50.))
                                .px(px(16.))
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .child(
                                    div()
                                        .w(px(42.))
                                        .text_color(t.accent)
                                        .font_weight(FontWeight::BOLD)
                                        .child(n.to_string()),
                                )
                                .child(
                                    div().flex_1().min_w_0().child(one(words)).child(soft(
                                        x["date"].as_str().unwrap_or("").to_string(),
                                        t,
                                    )),
                                )
                                .child(soft(size, t))
                                .child(
                                    round(
                                        SharedString::from(format!("del-{name}-{n}")),
                                        "trash",
                                        30.,
                                        false,
                                        t,
                                    )
                                    .on_click(cx.listener(
                                        move |s, _, _, cx| {
                                            let name = name.clone();
                                            s.ask(
                                                &format!("delete snapshot {n}?"),
                                                "The system can't be brought back to it any more.",
                                                "delete",
                                                true,
                                                move |s, _, cx| {
                                                    s.admin(
                                                        "the snapshot is gone",
                                                        vec![
                                                            "snapper".into(),
                                                            "-c".into(),
                                                            name.clone(),
                                                            "delete".into(),
                                                            n.to_string(),
                                                        ],
                                                        cx,
                                                    )
                                                },
                                                cx,
                                            )
                                        },
                                    )),
                                )
                        }),
                ),
            );
        }
        d.into_any_element()
    }
}

static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// "name<tab>json" on every line
pub fn snaps(t: &str) -> Vec<(String, Vec<Value>)> {
    t.lines()
        .filter_map(|l| {
            let (n, j) = l.split_once('\t')?;
            let v: Value = serde_json::from_str(j).ok()?;
            Some((n.to_string(), v[n].as_array()?.clone()))
        })
        .collect()
}

impl Render for Disks {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = begin(self, window, cx);
        let body = match self.tab {
            0 => self.space_view(&t, cx),
            1 => self.clean_view(&t, cx),
            2 => self.disk_view(&t, cx),
            _ => self.snap_view(&t, cx),
        };
        let head = Header::Tabs {
            left: vec![],
            tabs: tabs(
                "tab",
                &["space", "clean", "disks", "snapshots"],
                self.tab,
                92.,
                &t,
                cx,
                |s, i, _, cx| s.go(i, cx),
            ),
            right: vec![
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .children(self.busy.clone().map(|b| soft(format!("{b}…"), &t)))
                    .into_any_element(),
                round("again", "refresh", 34., false, &t)
                    .on_click(cx.listener(|s, _, _, cx| s.again(cx)))
                    .into_any_element(),
            ],
        };
        let form = self.form_view(&t, cx);
        frame(
            self,
            Self::TITLE,
            head,
            div().size_full().relative().child(body).children(form),
            window,
            &t,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    #[test]
    fn the_map_is_whole() {
        let v = [600., 300., 100., 50., 50., 20., 1.];
        let r = squares(&v, [10., 20., 400., 300.]);
        let k = 400. * 300. / v.iter().sum::<f64>();
        for (a, [x, y, w, h]) in v.iter().zip(&r) {
            assert!((*w as f64 * *h as f64 - a * k).abs() < 2., "{a} {w} {h}");
            assert!(*x >= 9.9 && *y >= 19.9 && x + w <= 410.1 && y + h <= 320.1);
        }
        assert!(
            squares(&[], [0., 0., 9., 9.]).is_empty()
                && squares(&[0., 0.], [0., 0., 9., 9.]).len() == 2
        );
    }
    #[test]
    fn snapshots() {
        let v = snaps(
            "root\t{\"root\": [{\"number\": 0}, {\"number\": 7, \"description\": \"x\"}]}\nbad\n",
        );
        assert_eq!(
            (v.len(), v[0].0.as_str(), v[0].1[1]["number"].as_u64()),
            (1, "root", Some(7))
        );
    }
}
