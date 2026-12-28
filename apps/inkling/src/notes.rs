//! notes: plain files of markdown in one folder; the vault of obsidian is one too
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use coral::area::{Area, AreaEvent};
use coral::input::{Input, InputEvent};
use coral::kit::*;
use coral::menu::MenuItem;
use coral::model::{date_text, home, plural, tilde};
use coral::motion::{glide, key, turn, warm};
use coral::theme::mix;
use coral::win::*;
use coral::{store, trash};
use gpui::prelude::*;
use gpui::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub path: PathBuf,
    pub name: String,
    pub at: SystemTime,
    pub text: String,
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    dir: Option<PathBuf>,
    pins: Vec<PathBuf>,
}
fn kept_file() -> PathBuf {
    store::state_dir("inkling").join("notes.json")
}

/// the folders that may hold notes: of obsidian, and our own
fn folders() -> Vec<PathBuf> {
    let v: Value = std::fs::read_to_string(store::config_home().join("obsidian/obsidian.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let mut v: Vec<PathBuf> = v["vaults"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|x| x.1["path"].as_str())
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .collect();
    let own = store::user_dir("DOCUMENTS")
        .unwrap_or_else(|| home().join("Documents"))
        .join("Notes");
    if !v.contains(&own) {
        v.push(own)
    }
    v
}

pub fn read(dir: &Path) -> Vec<Note> {
    let (mut v, mut todo) = (vec![], vec![dir.to_path_buf()]);
    while let Some(d) = todo.pop() {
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
                && let Ok(m) = e.metadata()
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
                return v;
            }
        }
    }
    v.sort_by_key(|n| std::cmp::Reverse(n.at));
    v
}

/// whole or not at all
fn write(p: &Path, t: &str) -> std::io::Result<SystemTime> {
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

fn first(t: &str) -> String {
    t.lines()
        .map(|l| {
            l.trim_start_matches(['#', '-', '*', '>', ' ', '[', ']', 'x'])
                .trim()
        })
        .find(|l| !l.is_empty())
        .unwrap_or("empty")
        .chars()
        .take(120)
        .collect()
}

pub struct Notes {
    core: Core<Notes>,
    kept: Kept,
    dir: PathBuf,
    notes: Vec<Note>,
    on: Option<PathBuf>,
    seen: SystemTime,
    dirty: bool,
    turn: u64,
    area: Entity<Area>,
    name: Entity<Input>,
    find: Entity<Input>,
    _subs: Vec<Subscription>,
}

impl Win for Notes {
    const TITLE: &'static str = "inkling";
    const ICON: &'static str = "notebook";
    fn core(&mut self) -> &mut Core<Self> {
        &mut self.core
    }
    fn may_close(&mut self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        self.save(cx);
        !self.dirty
    }
    fn key(
        &mut self,
        k: &str,
        m: Modifiers,
        _: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !m.control {
            return false;
        }
        match k {
            "n" => self.fresh(w, cx),
            "f" | "p" => {
                let f = self.find.read(cx).focus.clone();
                w.focus(&f, cx)
            }
            "s" => {
                self.save(cx);
                if !self.dirty {
                    self.say("saved, as it is all the time", "check", cx)
                }
            }
            "tab" | "pagedown" | "pageup" => {
                let v = self.shown(cx);
                let i = v
                    .iter()
                    .position(|n| Some(&n.path) == self.on.as_ref())
                    .unwrap_or(0) as isize
                    + if m.shift || k == "pageup" { -1 } else { 1 };
                if let Some(n) = usize::try_from(i).ok().and_then(|i| v.get(i)) {
                    let p = n.path.clone();
                    self.open(p, w, cx)
                }
            }
            _ => return false,
        }
        true
    }
}

impl Notes {
    pub fn new(
        dir: Option<PathBuf>,
        new: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Notes {
        let kept: Kept = store::read(&kept_file());
        let dir = dir
            .or(kept.dir.clone())
            .filter(|d| d.is_dir())
            .unwrap_or_else(|| folders().remove(0));
        std::fs::create_dir_all(&dir).ok();
        let area = cx.new(|cx| Area::new("", window, cx));
        let name = cx.new(|cx| Input::new("", "name", window, cx));
        let find = cx.new(|cx| Input::new("", "find in all notes", window, cx));
        let subs = vec![
            cx.subscribe_in(&area, window, |s, _, e, _, cx| match e {
                AreaEvent::Changed => {
                    s.dirty = true;
                    s.turn += 1;
                    let t = s.turn;
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(600))
                            .await;
                        this.update(cx, |s, cx| {
                            if s.turn == t {
                                s.save(cx)
                            }
                        })
                        .ok();
                    })
                    .detach();
                    cx.notify()
                }
                AreaEvent::Leave => s.save(cx),
            }),
            cx.subscribe_in(&name, window, |s, i, e, w, cx| match e {
                InputEvent::Submit | InputEvent::Down => {
                    let f = s.area.read(cx).focus.clone();
                    w.focus(&f, cx)
                }
                InputEvent::Blur => {
                    let t = i.read(cx).text().to_string();
                    s.rename(&t, cx)
                }
                InputEvent::Cancel => {
                    let n = s.now().map(|n| n.name.clone()).unwrap_or_default();
                    i.update(cx, |i, cx| i.set(&n, cx));
                    let f = s.area.read(cx).focus.clone();
                    w.focus(&f, cx)
                }
                _ => {}
            }),
            cx.subscribe_in(&find, window, |s, _, e, w, cx| match e {
                InputEvent::Submit | InputEvent::Down => {
                    if let Some(p) = s.shown(cx).first().map(|n| n.path.clone()) {
                        s.open(p, w, cx)
                    }
                }
                InputEvent::Cancel => {
                    s.find.update(cx, |i, cx| i.set("", cx));
                    let f = s.area.read(cx).focus.clone();
                    w.focus(&f, cx)
                }
                _ => cx.notify(),
            }),
        ];
        let mut s = Notes {
            core: Core::new(window, cx),
            kept,
            notes: read(&dir),
            dir,
            on: None,
            seen: SystemTime::UNIX_EPOCH,
            dirty: false,
            turn: 0,
            area,
            name,
            find,
            _subs: subs,
        };
        if new {
            s.fresh(window, cx)
        } else if let Some(p) = s.shown(cx).first().map(|n| n.path.clone()) {
            s.open(p, window, cx)
        }
        // obsidian, syncthing or another window may write too
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(2500))
                    .await;
                let Ok(d) = this.read_with(cx, |s, _| s.dir.clone()) else {
                    break;
                };
                let v = coral::off({
                    let d = d.clone();
                    move || read(&d)
                })
                .await;
                if this.update_in(cx, |s, w, cx| s.look(d, v, w, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        s
    }

    fn look(&mut self, dir: PathBuf, v: Vec<Note>, _: &mut Window, cx: &mut Context<Self>) {
        if dir != self.dir || self.dirty || v == self.notes {
            return;
        }
        if let Some(n) = self.now().cloned()
            && let Some(m) = v.iter().find(|m| m.path == n.path)
            && m.at > self.seen
            && m.text != self.area.read(cx).text()
        {
            let t = m.text.clone();
            self.seen = m.at;
            self.area.update(cx, |a, cx| a.set(&t, cx))
        }
        self.notes = v;
        cx.notify();
    }

    fn now(&self) -> Option<&Note> {
        let p = self.on.as_ref()?;
        self.notes.iter().find(|n| &n.path == p)
    }
    fn shown(&self, cx: &App) -> Vec<&Note> {
        let q = self.find.read(cx).text().trim().to_lowercase();
        let mut v: Vec<&Note> = self
            .notes
            .iter()
            .filter(|n| {
                q.is_empty()
                    || n.name.to_lowercase().contains(&q)
                    || n.text.to_lowercase().contains(&q)
            })
            .collect();
        v.sort_by_key(|n| {
            (
                !q.is_empty() && !n.name.to_lowercase().contains(&q),
                !self.kept.pins.contains(&n.path),
            )
        });
        v
    }

    fn open(&mut self, p: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.save(cx);
        if self.dirty {
            return;
        }
        let Some(n) = self.notes.iter().find(|n| n.path == p).cloned() else {
            return;
        };
        self.on = Some(p);
        self.seen = n.at;
        self.name.update(cx, |i, cx| i.set(&n.name, cx));
        self.area.update(cx, |a, cx| {
            a.set(&n.text, cx);
            a.top(cx)
        });
        let f = self.area.read(cx).focus.clone();
        window.focus(&f, cx);
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if !self.dirty {
            return;
        }
        let Some(p) = self.on.clone() else {
            self.dirty = false;
            return;
        };
        let t = self.area.read(cx).text().to_string();
        // somebody else has changed it meanwhile: both stay
        let other = std::fs::metadata(&p)
            .and_then(|m| m.modified())
            .is_ok_and(|m| m > self.seen)
            && std::fs::read_to_string(&p)
                .is_ok_and(|x| x != t && self.now().is_none_or(|n| n.text != x));
        let to = if other {
            trash::free(&p.with_file_name(format!(
                "{} (from here).md",
                p.file_stem().unwrap_or_default().to_string_lossy()
            )))
        } else {
            p.clone()
        };
        match write(&to, &t) {
            Ok(at) => {
                self.dirty = false;
                self.seen = at;
                if other {
                    self.on = Some(to.clone());
                    self.notes = read(&self.dir);
                    let n = self.now().map(|n| n.name.clone()).unwrap_or_default();
                    self.name.update(cx, |i, cx| i.set(&n, cx));
                    self.wrong(
                        "another program changed this note too: yours is kept beside it",
                        cx,
                    )
                } else if let Some(n) = self.notes.iter_mut().find(|n| n.path == p) {
                    n.text = t;
                    n.at = at;
                    self.notes.sort_by_key(|n| std::cmp::Reverse(n.at))
                }
            }
            Err(e) => self.wrong(format!("not saved: {e}"), cx),
        }
        cx.notify();
    }

    fn fresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save(cx);
        let p = trash::free(&self.dir.join(format!(
            "{}.md",
            jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H-%M")
        )));
        match write(&p, "") {
            Ok(at) => {
                self.find.update(cx, |i, cx| i.set("", cx));
                self.notes.insert(
                    0,
                    Note {
                        name: p
                            .file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                        path: p.clone(),
                        at,
                        text: String::new(),
                    },
                );
                self.open(p, window, cx)
            }
            Err(e) => self.wrong(e.to_string(), cx),
        }
    }

    fn rename(&mut self, to: &str, cx: &mut Context<Self>) {
        let (Some(n), to) = (self.now().cloned(), tidy(to)) else {
            return;
        };
        if to.is_empty() || to == n.name {
            let x = n.name.clone();
            self.name.update(cx, |i, cx| {
                if i.text() != x {
                    i.set(&x, cx)
                }
            });
            return;
        }
        self.save(cx);
        let p = n.path.with_file_name(format!("{to}.md"));
        match trash::rename_new(&n.path, &p) {
            Ok(()) => {
                for x in &mut self.kept.pins {
                    if *x == n.path {
                        *x = p.clone()
                    }
                }
                self.keep();
                if let Some(x) = self.notes.iter_mut().find(|x| x.path == n.path) {
                    (x.path, x.name) = (p.clone(), to)
                }
                self.on = Some(p)
            }
            Err(e) => {
                self.wrong(
                    if e.kind() == std::io::ErrorKind::AlreadyExists {
                        "there is a note with this name".into()
                    } else {
                        e.to_string()
                    },
                    cx,
                );
                self.name.update(cx, |i, cx| i.set(&n.name, cx))
            }
        }
        cx.notify();
    }

    fn keep(&self) {
        store::write(&kept_file(), &self.kept)
    }
    fn throw(&mut self, p: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.on.as_ref() == Some(&p) {
            self.save(cx)
        }
        match trash::trash(&p) {
            Ok(_) => {
                self.notes.retain(|n| n.path != p);
                self.say("the note is in the trash", "trash", cx);
                if self.on == Some(p) {
                    self.on = None;
                    self.dirty = false;
                    let next = self.shown(cx).first().map(|n| n.path.clone());
                    match next {
                        Some(n) => self.open(n, window, cx),
                        None => {
                            self.area.update(cx, |a, cx| a.set("", cx));
                            self.name.update(cx, |i, cx| i.set("", cx))
                        }
                    }
                }
            }
            Err(e) => self.wrong(e.to_string(), cx),
        }
        cx.notify();
    }

    fn note_menu(&mut self, p: PathBuf, at: Point<Pixels>, w: &mut Window, cx: &mut Context<Self>) {
        let pinned = self.kept.pins.contains(&p);
        let (a, b, c) = (p.clone(), p.clone(), p);
        self.popup(
            at,
            vec![
                MenuItem::act(
                    if pinned {
                        "let it go from the top"
                    } else {
                        "keep it at the top"
                    },
                    "pin",
                    "",
                    move |s: &mut Self, _, cx| {
                        if pinned {
                            s.kept.pins.retain(|x| *x != a)
                        } else {
                            s.kept.pins.push(a.clone())
                        }
                        s.keep();
                        cx.notify()
                    },
                ),
                MenuItem::act(
                    "show in files",
                    "folder-open",
                    "",
                    move |s: &mut Self, _, cx| {
                        if let Err(e) = coral::desktop::show(&b) {
                            s.wrong(e, cx)
                        }
                    },
                ),
                MenuItem::Line,
                MenuItem::act("to the trash", "trash", "", move |s: &mut Self, w, cx| {
                    s.throw(c.clone(), w, cx)
                }),
            ],
            w,
            cx,
        );
    }
}

impl Render for Notes {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = begin(self, window, cx);
        let q = self.find.read(cx).text().trim().to_lowercase();
        let v: Vec<Note> = self.shown(cx).into_iter().cloned().collect();
        let (n, th) = (v.len(), t.clone());
        let wide = f32::from(window.viewport_size().width);
        let side = glide(key("side"), if wide > 620. { 272. } else { 0. }, 300., 0.);
        let list = uniform_list(
            "notes",
            n,
            cx.processor(move |s, r: std::ops::Range<usize>, _, cx| {
                r.map(|i| {
                    let (x, t) = (&v[i], &th);
                    let k = key(("note", &x.path));
                    let on = s.on.as_ref() == Some(&x.path);
                    let (lit, over) = (turn(key((k, "on")), on, 240., 0.), warm(k));
                    // the words that were looked for, or how it begins
                    let line = if q.is_empty() {
                        first(&x.text)
                    } else {
                        x.text
                            .lines()
                            .find(|l| l.to_lowercase().contains(&q))
                            .map(|l| l.trim().to_string())
                            .unwrap_or_else(|| first(&x.text))
                    };
                    let secs =
                        x.at.duration_since(SystemTime::UNIX_EPOCH)
                            .map_or(0, |d| d.as_secs() as i64);
                    let (p, p2) = (x.path.clone(), x.path.clone());
                    div()
                        .h(px(74.))
                        .w_full()
                        .px(px(8.))
                        .child(
                            warmed(div().id(("note", i)), k)
                                .size_full()
                                .mb(px(4.))
                                .px(px(12.))
                                .py(px(8.))
                                .rounded(px(14.))
                                .bg(mix(faint(t.control, over), t.accent.alpha(0.2), lit))
                                .cursor_pointer()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(
                                            one(x.name.clone())
                                                .flex_1()
                                                .font_weight(FontWeight::SEMIBOLD),
                                        )
                                        .when(s.kept.pins.contains(&x.path), |d| {
                                            d.child(icon("pin", 13., t.accent))
                                        }),
                                )
                                .child(one(line).text_size(px(12.)).text_color(t.muted))
                                .child(soft(date_text(secs), t).text_size(px(10.5)))
                                .on_click(cx.listener(move |s, _, w, cx| s.open(p.clone(), w, cx)))
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                                        s.note_menu(p2.clone(), e.position, w, cx)
                                    }),
                                ),
                        )
                        .into_any_element()
                })
                .collect::<Vec<_>>()
            }),
        )
        .flex_1()
        .min_h_0();
        let dirs = folders();
        let left = div()
            .w(px(272.))
            .h_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div().px(px(12.)).child(
                    field(&t)
                        .child(icon("search", 15., t.muted))
                        .child(self.find.clone()),
                ),
            )
            .child(list)
            .child(
                div()
                    .px(px(14.))
                    .pb(px(12.))
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .when(dirs.len() > 1, |d| {
                        d.children(dirs.into_iter().enumerate().map(|(i, p)| {
                            let on = p == self.dir;
                            chip(
                                ("dir", i),
                                &p.file_name().unwrap_or_default().to_string_lossy(),
                                on,
                                &t,
                            )
                            .on_click(cx.listener(
                                move |s, _, w, cx| {
                                    if s.dir != p {
                                        s.save(cx);
                                        if s.dirty {
                                            return;
                                        }
                                        std::fs::create_dir_all(&p).ok();
                                        s.dir = p.clone();
                                        s.kept.dir = Some(p.clone());
                                        s.keep();
                                        s.on = None;
                                        s.notes = read(&p);
                                        match s.shown(cx).first().map(|n| n.path.clone()) {
                                            Some(n) => s.open(n, w, cx),
                                            None => {
                                                s.area.update(cx, |a, cx| a.set("", cx));
                                                s.name.update(cx, |i, cx| i.set("", cx))
                                            }
                                        }
                                        cx.notify()
                                    }
                                },
                            ))
                        }))
                    }),
            );
        let words = self.area.read(cx).text().split_whitespace().count();
        let there = self.on.is_some();
        let page = card(&t)
            .flex_1()
            .min_w_0()
            .h_full()
            .mr(px(14.))
            .ml(px(14. * (1. - side / 272.)))
            .overflow_hidden()
            .flex()
            .flex_col()
            .map(|d| {
                if there {
                    d.child(
                        div()
                            .flex_none()
                            .px(px(30.))
                            .pt(px(20.))
                            .pb(px(6.))
                            .text_size(px(22.))
                            .line_height(px(30.))
                            .font_weight(FontWeight::BOLD)
                            .child(self.name.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .pl(px(30.))
                            .pr(px(20.))
                            .child(self.area.clone()),
                    )
                } else {
                    d.items_center()
                        .justify_center()
                        .gap(px(12.))
                        .child(icon("notebook", 40., t.accent.alpha(0.8)))
                        .child(bold("no notes yet", 15.))
                        .child(soft(
                            format!("ctrl n makes one in {}", tilde(&self.dir)),
                            &t,
                        ))
                }
            });
        let body = div()
            .size_full()
            .flex()
            .pb(px(14.))
            .when(side > 1., |d| {
                d.child(
                    div()
                        .flex_none()
                        .w(px(side))
                        .h_full()
                        .overflow_hidden()
                        .child(left),
                )
            })
            .child(page);
        let head = vec![
            space(),
            soft(
                if there {
                    format!(
                        "{}{}",
                        plural(words, "word"),
                        if self.dirty { "  ·  writing…" } else { "" }
                    )
                } else {
                    String::new()
                },
                &t,
            )
            .flex_none()
            .mr(px(8.))
            .into_any_element(),
            round("new", "plus", 34., true, &t)
                .on_click(cx.listener(|s, _, w, cx| s.fresh(w, cx)))
                .into_any_element(),
            round("throw", "trash", 34., false, &t)
                .on_click(cx.listener(|s, _, w, cx| {
                    if let Some(p) = s.on.clone() {
                        s.throw(p, w, cx)
                    }
                }))
                .into_any_element(),
        ];
        frame(self, Self::TITLE, head, body, window, &t, cx)
    }
}

#[cfg(test)]
impl Notes {
    pub fn count(&self) -> usize {
        self.notes.len()
    }
    pub fn quiet(&self) -> bool {
        !self.dirty
    }
    pub fn path(&self) -> Option<PathBuf> {
        self.on.clone()
    }
    pub fn written(&self, cx: &App) -> String {
        self.area.read(cx).text().into()
    }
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
    }
}
