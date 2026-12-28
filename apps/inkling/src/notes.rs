//! the window: the list of notes, the page, and what stands beside it
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use coral::area::{Area, AreaEvent};
use coral::input::{Input, InputEvent};
use coral::kit::*;
use coral::menu::MenuItem;
use coral::model::{date_text, plural, tilde};
use coral::motion::{glide, key, turn, warm};
use coral::theme::mix;
use coral::trash;
use coral::win::*;
use gpui::prelude::*;
use gpui::*;

use crate::graph::{self, Graph};
use crate::links::{self, Index, Names};
use crate::palette::Palette;
use crate::plugins::{self, Act, Command, Panel, Plugin, Snap};
use crate::vault::{self, Kept, Note, first, read, tidy, write};
use crate::{aside, pages, palette, sync};

/// what is in the place of the page
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum View {
    #[default]
    Note,
    Graph,
    Plugins,
    Sync,
    Versions,
}

/// how the window begins
#[derive(Default)]
pub struct Start {
    pub dir: Option<PathBuf>,
    pub note: Option<PathBuf>,
    pub new: bool,
    pub view: View,
}

pub struct Notes {
    core: Core<Notes>,
    pub kept: Kept,
    pub dir: PathBuf,
    pub notes: Arc<Vec<Note>>,
    /// what is between them; it comes a moment after a change
    pub index: Arc<Index>,
    indexed: u64,
    on: Option<PathBuf>,
    seen: SystemTime,
    dirty: bool,
    turn: u64,
    pub area: Entity<Area>,
    name: Entity<Input>,
    find: Entity<Input>,
    pub view: View,
    pub graph: Graph,
    pub palette: Option<Palette>,
    /// which of the names after `[[` is chosen, and where they were sent away
    pick: usize,
    no_names: Option<usize>,
    pub plugins: Vec<Arc<Plugin>>,
    pub commands: Vec<Command>,
    pub panels: Vec<Panel>,
    /// what went wrong in a plugin the last time
    pub bad: HashMap<String, String>,
    asked: u64,
    /// this save was made by a plugin: it is not told about it
    hooked: bool,
    pub source: Entity<Input>,
    pub address: Entity<Input>,
    pub step: Step,
    pub versions: Vec<sync::Version>,
    pub version: Option<(usize, String)>,
    _subs: Vec<Subscription>,
}

/// how it goes with the other machines
pub struct Step {
    pub state: sync::State,
    pub busy: bool,
    pub trouble: Option<String>,
    /// something was written that others have not
    pub fresh: bool,
    pub wrote: Instant,
    pub tried: Option<Instant>,
}

impl Win for Notes {
    const TITLE: &'static str = "inkling";
    const ICON: &'static str = "notebook";
    fn core(&mut self) -> &mut Core<Self> {
        &mut self.core
    }
    fn may_close(&mut self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        self.save(cx);
        if !self.dirty && self.synced() && self.step.fresh && !self.step.busy && !cfg!(test) {
            // the last words go to the other machines without the window
            if let Ok(me) = std::env::current_exe() {
                let dir = self.dir.to_string_lossy();
                start(&me.to_string_lossy(), &["--sync", &dir]).ok();
            }
        }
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
        if k == "escape" && self.palette.is_some() {
            self.palette = None;
            self.focus_page(w, cx);
            return true;
        }
        if k == "escape" && self.view != View::Note {
            self.look_at(View::Note, w, cx);
            return true;
        }
        if !m.control {
            return false;
        }
        match k {
            "k" => palette::open(self, w, cx),
            "p" if m.shift => palette::open(self, w, cx),
            "g" => {
                let v = if self.view == View::Graph {
                    View::Note
                } else {
                    View::Graph
                };
                self.look_at(v, w, cx)
            }
            "l" => {
                self.kept.plain = !self.kept.plain;
                self.kept.write();
                cx.notify()
            }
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
                    self.show_note(p, None, w, cx)
                }
            }
            _ => {
                let said = format!("ctrl-{}{k}", if m.shift { "shift-" } else { "" });
                let Some(c) = self.commands.iter().find(|c| c.keys == said).cloned() else {
                    return false;
                };
                self.run(c, w, cx)
            }
        }
        true
    }
}

impl Notes {
    pub fn new(begin: Start, window: &mut Window, cx: &mut Context<Self>) -> Notes {
        let kept = Kept::read();
        let dir = begin
            .dir
            .or(kept.dir.clone())
            .filter(|d| d.is_dir())
            .unwrap_or_else(|| kept.folders().remove(0));
        std::fs::create_dir_all(&dir).ok();
        let area = cx.new(|cx| Area::new("", window, cx));
        let name = cx.new(|cx| Input::new("", "name", window, cx));
        let find = cx.new(|cx| Input::new("", "find in all notes", window, cx));
        let source = cx.new(|cx| Input::new("", "a folder or a git address", window, cx));
        let address = cx.new(|cx| Input::new("", "git@server:me/notes.git", window, cx));
        let subs = vec![
            cx.subscribe_in(&area, window, |s, _, e, w, cx| match e {
                AreaEvent::Follow(i) => s.follow(*i, w, cx),
                AreaEvent::Picture(p) => s.keep_picture(p, cx),
                AreaEvent::Changed => {
                    s.dirty = true;
                    s.pick = 0;
                    s.no_names = None;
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
                        s.show_note(p, None, w, cx)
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
            notes: Arc::new(read(&dir)),
            index: Default::default(),
            indexed: 0,
            dir,
            on: None,
            seen: SystemTime::UNIX_EPOCH,
            dirty: false,
            turn: 0,
            area,
            name,
            find,
            view: View::Note,
            graph: Graph::default(),
            palette: None,
            pick: 0,
            no_names: None,
            plugins: vec![],
            commands: vec![],
            panels: vec![],
            bad: HashMap::new(),
            asked: 0,
            hooked: false,
            source,
            address,
            step: Step {
                state: sync::State::default(),
                busy: false,
                trouble: None,
                fresh: true,
                wrote: Instant::now(),
                tried: None,
            },
            versions: vec![],
            version: None,
            _subs: subs,
        };
        s.load_plugins(cx);
        s.changed(cx);
        s.ask_state(cx);
        if begin.new {
            s.fresh(window, cx)
        } else if let Some(p) = begin.note.filter(|p| s.notes.iter().any(|n| n.path == *p)) {
            s.open(p, window, cx)
        } else if let Some(p) = s.shown(cx).first().map(|n| n.path.clone()) {
            s.open(p, window, cx)
        }
        if begin.view != View::Note {
            s.look_at(begin.view, window, cx)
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
                let alive = this.update_in(cx, |s, _, cx| {
                    s.look(d, v, cx);
                    s.maybe_sync(cx)
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        s
    }

    fn look(&mut self, dir: PathBuf, v: Vec<Note>, cx: &mut Context<Self>) {
        if dir != self.dir || self.dirty || v == *self.notes {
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
        self.notes = Arc::new(v);
        self.wrote(cx);
        cx.notify();
    }

    pub fn now(&self) -> Option<&Note> {
        let p = self.on.as_ref()?;
        self.notes.iter().find(|n| &n.path == p)
    }
    pub fn path_now(&self) -> Option<PathBuf> {
        self.on.clone()
    }
    fn shown(&self, cx: &App) -> Vec<&Note> {
        let q = self.find.read(cx).text().trim().to_lowercase();
        // a tag is meant as a tag, wherever it is written
        let tagged: HashSet<&Path> = match q.strip_prefix('#') {
            Some(t) if !t.is_empty() => self
                .index
                .paths
                .iter()
                .zip(&self.index.tags)
                .filter(|(_, v)| v.iter().any(|x| x.to_lowercase().starts_with(t)))
                .map(|(p, _)| p.as_path())
                .collect(),
            _ => HashSet::new(),
        };
        let mut v: Vec<&Note> = self
            .notes
            .iter()
            .filter(|n| {
                q.is_empty()
                    || tagged.contains(n.path.as_path())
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
        // a new name that was typed a moment ago counts
        let typed = self.name.read(cx).text().to_string();
        let was = self.on.clone();
        if self.now().is_some_and(|n| n.name != typed) {
            self.rename(&typed, cx)
        }
        let p = if was.as_ref() == Some(&p) {
            self.on.clone().unwrap_or(p)
        } else {
            p
        };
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
        self.view = View::Note;
        self.focus_page(window, cx);
        self.ask_plugins(cx);
        if self.graph.near {
            self.fill_graph(cx)
        }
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
                    self.notes = Arc::new(read(&self.dir));
                    let n = self.now().map(|n| n.name.clone()).unwrap_or_default();
                    self.name.update(cx, |i, cx| i.set(&n, cx));
                    self.wrong(
                        "another program changed this note too: yours is kept beside it",
                        cx,
                    )
                } else {
                    let v = Arc::make_mut(&mut self.notes);
                    if let Some(n) = v.iter_mut().find(|n| n.path == p) {
                        n.text = t;
                        n.at = at;
                        v.sort_by_key(|n| std::cmp::Reverse(n.at))
                    }
                }
                self.wrote(cx);
                self.tell_plugins(to, cx)
            }
            Err(e) => self.wrong(format!("not saved: {e}"), cx),
        }
        cx.notify();
    }

    pub fn fresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save(cx);
        let p = trash::free(&self.dir.join(format!(
            "{}.md",
            jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H-%M")
        )));
        match write(&p, "") {
            Ok(at) => {
                self.find.update(cx, |i, cx| i.set("", cx));
                self.known(&p, at, String::new(), cx);
                self.open(p, window, cx)
            }
            Err(e) => self.wrong(e.to_string(), cx),
        }
    }

    pub fn rename(&mut self, to: &str, cx: &mut Context<Self>) {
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
        if self.dirty {
            return;
        }
        let find = Names::new(&self.dir, &self.notes);
        let old = self.notes.iter().position(|x| x.path == n.path);
        let p = n.path.with_file_name(format!("{to}.md"));
        match trash::rename_new(&n.path, &p) {
            Ok(()) => {
                for x in &mut self.kept.pins {
                    if *x == n.path {
                        *x = p.clone()
                    }
                }
                self.kept.write();
                for v in self.kept.made.values_mut() {
                    if v.remove(&n.path) {
                        v.insert(p.clone());
                    }
                }
                self.on = Some(p.clone());
                // as it is called now, not as it was typed
                self.name.update(cx, |i, cx| {
                    if i.text() != to {
                        i.set(&to, cx)
                    }
                });
                if let Some(x) = Arc::make_mut(&mut self.notes)
                    .iter_mut()
                    .find(|x| x.path == n.path)
                {
                    (x.path, x.name) = (p.clone(), to.clone())
                }
                if let Some(old) = old {
                    self.relink(&find, old, &n.path, &p, &to, cx)
                }
                self.wrote(cx)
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

    /// the links in all notes to one that is called otherwise now
    fn relink(
        &mut self,
        find: &Names,
        old: usize,
        was: &Path,
        p: &Path,
        to: &str,
        cx: &mut Context<Self>,
    ) {
        let whole = p
            .strip_prefix(&self.dir)
            .unwrap_or(p)
            .to_string_lossy()
            .trim_end_matches(".md")
            .to_string();
        let one = |n: &Note| n.path == p || n.name.to_lowercase() != to.to_lowercase();
        let whole = (!self.notes.iter().all(one)).then_some(whole.as_str());
        let mut n = 0;
        for x in Arc::make_mut(&mut self.notes) {
            // the index of names knows it by its old place
            let me = if x.path == p { was } else { &x.path };
            if links::renamed(&x.text, me, find, old, to, whole).is_none() {
                continue;
            }
            // on the disk it may be newer than here
            let Some(t) = std::fs::read_to_string(&x.path)
                .ok()
                .and_then(|t| links::renamed(&t, me, find, old, to, whole))
            else {
                continue;
            };
            match write(&x.path, &t) {
                Ok(at) => {
                    if x.path == p {
                        self.seen = at;
                        self.area.update(cx, |a, cx| a.set(&t, cx))
                    }
                    (x.text, x.at) = (t, at);
                    n += 1
                }
                Err(e) => eprintln!("{}: {e}", x.path.display()),
            }
        }
        if n > 0 {
            self.say(
                format!("the links in {} follow the new name", plural(n, "note")),
                "link",
                cx,
            )
        }
    }

    fn throw(&mut self, p: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.on.as_ref() == Some(&p) {
            self.save(cx)
        }
        match trash::trash(&p) {
            Ok(_) => {
                Arc::make_mut(&mut self.notes).retain(|n| n.path != p);
                self.wrote(cx);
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
        let (a, b, d, c) = (p.clone(), p.clone(), p.clone(), p);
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
                        s.kept.write();
                        cx.notify()
                    },
                ),
                MenuItem::act(
                    "earlier versions",
                    "history",
                    "",
                    move |s: &mut Self, w, cx| {
                        s.show_note(d.clone(), None, w, cx);
                        s.look_at(View::Versions, w, cx)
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

/// moving around, and what the parts tell each other
impl Notes {
    pub fn focus_page(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let f = if self.view == View::Note && self.on.is_some() {
            self.area.read(cx).focus.clone()
        } else {
            self.core.focus.clone()
        };
        w.focus(&f, cx);
        cx.notify()
    }
    pub fn look_at(&mut self, v: View, w: &mut Window, cx: &mut Context<Self>) {
        self.save(cx);
        self.view = v;
        match v {
            View::Graph => {
                self.graph.all();
                self.fill_graph(cx)
            }
            View::Sync => self.ask_state(cx),
            View::Versions => self.ask_versions(cx),
            View::Note | View::Plugins => {}
        }
        self.focus_page(w, cx)
    }
    pub fn show_note(
        &mut self,
        p: PathBuf,
        line: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.on.as_ref() == Some(&p) {
            self.view = View::Note;
            self.focus_page(w, cx)
        } else {
            self.open(p, w, cx)
        }
        if let Some(n) = line {
            self.area.update(cx, |a, cx| a.to_line(n, cx))
        }
    }
    /// a note as a plugin calls it
    pub fn show_named(
        &mut self,
        n: &str,
        line: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let find = Names::new(&self.dir, &self.notes);
        match find.find(n, None).map(|i| self.notes[i].path.clone()) {
            Some(p) => self.show_note(p, line, w, cx),
            None => self.wrong(format!("there is no note {n}"), cx),
        }
    }
    /// another folder with notes
    pub fn go(&mut self, p: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        self.save(cx);
        if self.dir == p || self.dirty {
            return;
        }
        if let Err(e) = std::fs::create_dir_all(&p) {
            return self.wrong(format!("{}: {e}", tilde(&p)), cx);
        }
        self.dir = p.clone();
        self.kept.know(&p);
        self.kept.dir = Some(p.clone());
        self.kept.write();
        self.on = None;
        self.notes = Arc::new(read(&p));
        self.graph = Graph::default();
        self.versions.clear();
        self.version = None;
        self.step.state = sync::State::default();
        (self.step.trouble, self.step.tried, self.step.fresh) = (None, None, true);
        self.changed(cx);
        self.ask_state(cx);
        match self.shown(cx).first().map(|n| n.path.clone()) {
            Some(n) => self.open(n, w, cx),
            None => {
                self.area.update(cx, |a, cx| a.set("", cx));
                self.name.update(cx, |i, cx| i.set("", cx))
            }
        }
        cx.notify()
    }
    pub fn choose_folder(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let r = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("a folder with notes".into()),
        });
        cx.spawn_in(w, async move |this, cx| {
            if let Ok(Ok(Some(v))) = r.await
                && let Some(p) = v.into_iter().next()
            {
                this.update_in(cx, |s, w, cx| s.go(p, w, cx)).ok();
            }
        })
        .detach()
    }

    pub fn look_for(&mut self, q: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.find.update(cx, |i, cx| i.set(q, cx));
        let f = self.find.read(cx).focus.clone();
        w.focus(&f, cx);
        cx.notify()
    }
    /// what stands at a place of the open note
    fn follow(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(l) = links::under(self.area.read(cx).text(), i) else {
            return;
        };
        if l.kind == links::Kind::Tag {
            self.look_for(&format!("#{}", l.to), w, cx)
        } else if l.outside() {
            // other addresses may start any program
            let low = l.to.to_lowercase();
            if ["http://", "https://", "mailto:"]
                .iter()
                .any(|s| low.starts_with(s))
            {
                cx.open_url(&l.to)
            } else {
                self.wrong("only addresses of the web are opened from a note", cx)
            }
        } else if l.file() {
            let Some(p) = self.file(&l.to) else {
                return self.wrong(format!("there is no {} here", l.to), cx);
            };
            if let Err(e) = coral::desktop::show(&p) {
                self.wrong(e, cx)
            }
        } else {
            self.follow_name(&l.to, &l.part, w, cx)
        }
    }
    /// a picture or a document that belongs to the notes: beside the open one, or anywhere
    pub fn file(&self, name: &str) -> Option<PathBuf> {
        let root = std::fs::canonicalize(&self.dir).ok()?;
        let good = |p: PathBuf| {
            std::fs::canonicalize(&p)
                .ok()
                .filter(|p| p.is_file() && p.starts_with(&root))
        };
        let here = self
            .on
            .as_ref()
            .and_then(|p| p.parent())
            .unwrap_or(&self.dir);
        let name = name.trim_start_matches('/');
        good(here.join(name)).or_else(|| good(self.dir.join(name)))
    }
    /// the note of this name; when nobody has written it, it begins now
    pub fn follow_name(&mut self, to: &str, part: &str, w: &mut Window, cx: &mut Context<Self>) {
        let find = Names::new(&self.dir, &self.notes);
        let p = if to.is_empty() {
            self.on.clone()
        } else {
            find.find(to, self.on.as_deref())
                .map(|i| self.notes[i].path.clone())
        };
        if let Some(p) = p {
            let line = self.notes.iter().find(|n| n.path == p).and_then(|n| {
                let part = part.trim().to_lowercase();
                links::headings(&n.text)
                    .into_iter()
                    .find(|h| !part.is_empty() && h.1.to_lowercase() == part)
                    .map(|h| h.2)
            });
            return self.show_note(p, line, w, cx);
        }
        let Some(p) = vault::place(&self.dir, to) else {
            return self.wrong("a note can't be called so", cx);
        };
        self.save(cx);
        if self.dirty {
            return;
        }
        match vault::create(&p, "") {
            Ok(()) => {
                self.known(&p, SystemTime::now(), String::new(), cx);
                self.open(p, w, cx)
            }
            Err(e) => self.wrong(e.to_string(), cx),
        }
    }
    /// a note that is on the disk since now
    fn known(&mut self, p: &Path, at: SystemTime, text: String, cx: &mut Context<Self>) {
        let at = std::fs::metadata(p)
            .and_then(|m| m.modified())
            .unwrap_or(at);
        let v = Arc::make_mut(&mut self.notes);
        v.retain(|n| n.path != p);
        v.insert(
            0,
            Note {
                name: p
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                path: p.into(),
                at,
                text,
            },
        );
        self.wrote(cx)
    }
    fn keep_picture(&mut self, p: &Image, cx: &mut Context<Self>) {
        let Some(d) = self.on.as_ref().and_then(|p| p.parent()) else {
            return;
        };
        let e = match p.format {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Webp => "webp",
            ImageFormat::Gif => "gif",
            ImageFormat::Svg => "svg",
            ImageFormat::Bmp => "bmp",
            _ => return self.wrong("this kind of picture can't be kept", cx),
        };
        let p2 = trash::free(&d.join(format!(
            "Pasted image {}.{e}",
            jiff::ZonedDateTime::now().strftime("%Y%m%d%H%M%S")
        )));
        match std::fs::write(&p2, &p.bytes) {
            Ok(()) => {
                let n = p2
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                self.area
                    .update(cx, |a, cx| a.insert(&format!("![[{n}]]"), cx))
            }
            Err(e) => self.wrong(format!("the picture is not kept: {e}"), cx),
        }
    }

    fn wrote(&mut self, cx: &mut Context<Self>) {
        self.step.fresh = true;
        self.step.wrote = Instant::now();
        self.changed(cx)
    }
    /// the notes are others than before: the links are looked through behind the window
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.indexed += 1;
        let (n, dir, notes) = (self.indexed, self.dir.clone(), self.notes.clone());
        later(
            cx,
            move || Arc::new(Index::new(&dir, &notes)),
            move |s: &mut Self, x, cx| {
                if s.indexed == n {
                    s.index = x;
                    if s.view == View::Graph {
                        s.fill_graph(cx)
                    }
                    s.ask_plugins(cx)
                }
            },
        )
    }
    pub fn fill_graph(&mut self, cx: &mut Context<Self>) {
        let calm = coral::motion::factor() == 0. || cx.global::<coral::theme::Theme>().calm;
        let (x, now) = (self.index.clone(), self.on.clone());
        self.graph.fill(&x, now.as_deref(), calm);
        cx.notify()
    }
}

/// names after `[[`
impl Notes {
    /// what is typed of a name, and the names that fit
    fn names(&self, cx: &App) -> Option<(std::ops::Range<usize>, Vec<String>)> {
        let a = self.area.read(cx);
        if !a.picked().is_empty() || a.text().is_empty() {
            return None;
        }
        let (t, c) = (a.text(), a.cursor());
        let from = t[..c].rfind('\n').map_or(0, |i| i + 1);
        let at = from + t[from..c].rfind("[[")? + 2;
        let q = &t[at..c];
        if q.contains(['[', ']', '|', '#']) || q.len() > 200 || self.no_names == Some(at) {
            return None;
        }
        // a link that is whole already
        let rest = t[c..].split('\n').next().unwrap_or_default();
        if rest
            .find("]]")
            .is_some_and(|z| z > 0 && !rest[..z].contains("[["))
        {
            return None;
        }
        let q = q.to_lowercase();
        let mut v: Vec<(bool, usize)> = self
            .notes
            .iter()
            .enumerate()
            .filter(|(_, n)| Some(&n.path) != self.on.as_ref())
            .filter_map(|(i, n)| {
                let n = n.name.to_lowercase();
                n.contains(&q).then(|| (!n.starts_with(&q), i))
            })
            .collect();
        v.sort();
        v.truncate(8);
        if v.is_empty() {
            return None;
        }
        let find = Names::new(&self.dir, &self.notes);
        Some((at..c, v.into_iter().map(|x| find.call(x.1)).collect()))
    }
    fn names_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let k = e.keystroke.key.as_str();
        if e.keystroke.modifiers.control
            || !matches!(k, "up" | "down" | "enter" | "tab" | "escape")
            || !self.area.read(cx).focus.is_focused(w)
            || self.core.menu.is_some()
            || self.core.asks()
        {
            return;
        }
        let Some((r, v)) = self.names(cx) else {
            return;
        };
        let at = self.pick.min(v.len() - 1);
        match k {
            "up" => self.pick = (at + v.len() - 1) % v.len(),
            "down" => self.pick = (at + 1) % v.len(),
            "escape" => self.no_names = Some(r.start),
            _ => self.name_in(r, &v[at], cx),
        }
        cx.stop_propagation();
        cx.notify()
    }
    fn name_in(&mut self, r: std::ops::Range<usize>, n: &str, cx: &mut Context<Self>) {
        self.area.update(cx, |a, cx| {
            let z = if a.text()[r.end..].starts_with("]]") {
                r.end + 2
            } else {
                r.end
            };
            a.change(r.start..z, &format!("{n}]]"), cx)
        })
    }
    fn names_box(
        &mut self,
        w: &Window,
        t: &coral::theme::Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.area.read(cx).focus.is_focused(w) {
            return None;
        }
        let (r, v) = self.names(cx)?;
        let b = self.area.read(cx).caret()?;
        let on = self.pick.min(v.len() - 1);
        let (size, tall) = (w.viewport_size(), v.len() as f32 * 32. + 12.);
        // under the line, or above it when there is no room
        let y = if f32::from(size.height - b.bottom()) < tall + 12. {
            b.top() - px(tall + 4.)
        } else {
            b.bottom() + px(4.)
        };
        let x = b.left().min(size.width - px(292.)).max(px(8.));
        // the body of the window begins under its head
        Some(
            sheet(t)
                .absolute()
                .left(x)
                .top(y - px(52.))
                .w(px(280.))
                .p(px(6.))
                .rounded(px(14.))
                .children(v.into_iter().enumerate().map(|(i, n)| {
                    let (r, m) = (r.clone(), n.clone());
                    div()
                        .id(("name", i))
                        .h(px(32.))
                        .px(px(10.))
                        .rounded(px(9.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .cursor_pointer()
                        .when(i == on, |d| d.bg(t.accent.alpha(0.2)))
                        .hover(|d| d.bg(t.control))
                        .child(icon("note", 14., t.muted))
                        .child(one(n).flex_1())
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |s, _, _, cx| {
                                cx.stop_propagation();
                                s.name_in(r.clone(), &m, cx)
                            }),
                        )
                }))
                .into_any_element(),
        )
    }
}

/// plugins
impl Notes {
    pub fn plugin_on(&self, id: &str) -> bool {
        match &self.kept.plugins {
            Some(v) => v.iter().any(|x| x == id),
            None => id.starts_with("own:"),
        }
    }
    pub fn turn_plugin(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        let mut v: Vec<String> = self
            .plugins
            .iter()
            .map(|p| p.id.clone())
            .filter(|x| x != id && self.plugin_on(x))
            .collect();
        if on {
            v.push(id.into())
        }
        self.kept.plugins = Some(v);
        self.kept.write();
        self.bad.remove(id);
        self.ask_plugins(cx);
        cx.notify()
    }
    /// their files are read again
    pub fn load_plugins(&mut self, cx: &mut Context<Self>) {
        later(cx, plugins::all, |s: &mut Self, v, cx| {
            s.plugins = v;
            s.bad.clear();
            s.ask_plugins(cx)
        })
    }
    pub fn add_plugin(&mut self, from: String, cx: &mut Context<Self>) {
        if from.trim().is_empty() {
            return;
        }
        later(
            cx,
            move || plugins::add(&from).map(|id| (id, plugins::all())),
            |s: &mut Self, r, cx| match r {
                Ok((id, v)) => {
                    s.plugins = v;
                    s.source.update(cx, |i, cx| i.set("", cx));
                    s.ask_plugins(cx);
                    let on = s.plugin_on(&id);
                    s.say(
                        if on {
                            "the plugin is up to date"
                        } else {
                            "it is here, turn it on when you trust it"
                        },
                        "apps",
                        cx,
                    )
                }
                Err(e) => s.wrong(e, cx),
            },
        )
    }
    pub fn drop_plugin(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(d) = self
            .plugins
            .iter()
            .find(|p| p.id == id)
            .and_then(|p| p.dir.clone())
        else {
            return;
        };
        match trash::trash(&d) {
            Ok(_) => {
                self.turn_plugin(id, false, cx);
                self.load_plugins(cx);
                self.say("the plugin is in the trash", "trash", cx)
            }
            Err(e) => self.wrong(e.to_string(), cx),
        }
    }

    fn snap(&self, cx: &App) -> Arc<Snap> {
        let a = self.area.read(cx);
        Arc::new(Snap {
            dir: self.dir.clone(),
            notes: self.notes.clone(),
            index: self.index.clone(),
            now: self.on.clone().map(|p| (p, a.text().to_string())),
            picked: a.picked().into(),
        })
    }
    fn working(&self) -> Vec<Arc<Plugin>> {
        self.plugins
            .iter()
            .filter(|p| p.bad.is_none() && self.plugin_on(&p.id))
            .cloned()
            .collect()
    }
    /// what they offer now
    pub fn ask_plugins(&mut self, cx: &mut Context<Self>) {
        self.asked += 1;
        let (n, snap, v) = (self.asked, self.snap(cx), self.working());
        later(
            cx,
            move || {
                let (mut c, mut p, mut bad) = (vec![], vec![], vec![]);
                for x in v {
                    match x.commands(&snap) {
                        Ok(v) => c.extend(v),
                        Err(e) => bad.push((x.id.clone(), e)),
                    }
                    match x.panels(&snap) {
                        Ok(v) => p.extend(v),
                        Err(e) => bad.push((x.id.clone(), e)),
                    }
                }
                (c, p, bad)
            },
            move |s: &mut Self, (c, p, bad), _| {
                if s.asked == n {
                    (s.commands, s.panels) = (c, p);
                    s.bad.extend(bad)
                }
            },
        )
    }
    pub fn run(&mut self, c: Command, w: &mut Window, cx: &mut Context<Self>) {
        self.save(cx);
        let Some(p) = self.working().into_iter().find(|p| p.id == c.plugin) else {
            return;
        };
        let (snap, id) = (self.snap(cx), c.plugin.clone());
        cx.spawn_in(w, async move |this, cx| {
            let r = coral::off(move || p.run(&snap, &c.id, c.arg)).await;
            this.update_in(cx, |s, w, cx| match r {
                Ok(v) => s.perform(&id, v, w, cx),
                Err(e) => {
                    s.wrong(format!("the plugin: {e}"), cx);
                    s.bad.insert(id, e);
                }
            })
            .ok();
        })
        .detach()
    }
    fn tell_plugins(&mut self, p: PathBuf, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.hooked) {
            return;
        }
        for x in self.working().into_iter().filter(|x| x.has("on_save", 1)) {
            let (snap, p, turn, id) = (self.snap(cx), p.clone(), self.turn, x.id.clone());
            later(
                cx,
                move || x.saved(&snap, &p),
                move |s: &mut Self, r, cx| match r {
                    // one has written on since then: it is told the next time
                    Ok(v) if s.turn == turn => {
                        let was = s.turn;
                        for a in v {
                            if !matches!(a, Act::Open(..)) {
                                s.act(&id, a, cx)
                            }
                        }
                        s.hooked = s.turn != was || s.dirty
                    }
                    Ok(_) => {}
                    Err(e) => {
                        s.bad.insert(id, e);
                    }
                },
            )
        }
    }
    fn perform(&mut self, id: &str, v: Vec<Act>, w: &mut Window, cx: &mut Context<Self>) {
        for a in v {
            match a {
                Act::Open(n, line) => self.show_named(&n, line, w, cx),
                a => self.act(id, a, cx),
            }
        }
        cx.notify()
    }
    fn act(&mut self, id: &str, a: Act, cx: &mut Context<Self>) {
        let place = |n: &str| {
            let find = Names::new(&self.dir, &self.notes);
            find.find(n, None)
                .map(|i| self.notes[i].path.clone())
                .or_else(|| vault::place(&self.dir, n))
        };
        match a {
            Act::Say(t, bad) => {
                let t: String = t.chars().take(300).collect();
                if bad {
                    self.wrong(t, cx)
                } else {
                    self.say(t, "apps", cx)
                }
            }
            Act::Insert(t) if self.on.is_some() => self.area.update(cx, |a, cx| a.insert(&t, cx)),
            Act::Replace(t) if self.on.is_some() => self.area.update(cx, |a, cx| a.replace(&t, cx)),
            Act::Insert(_) | Act::Replace(_) => self.wrong("no note is open", cx),
            Act::Create(n, t) | Act::Write(n, t) if place(&n).is_none_or(|p| !p.exists()) => {
                let Some(p) = vault::place(&self.dir, &n) else {
                    return self.wrong(format!("a note can't be called {n}"), cx);
                };
                match vault::create(&p, &t) {
                    Ok(()) => {
                        self.kept
                            .made
                            .entry(id.into())
                            .or_default()
                            .insert(p.clone());
                        self.kept.write();
                        self.known(&p, SystemTime::now(), t, cx)
                    }
                    Err(e) => self.wrong(format!("{n}: {e}"), cx),
                }
            }
            Act::Create(n, _) => self.wrong(format!("there is a note {n} already"), cx),
            Act::Write(n, t) => {
                let Some(p) = place(&n) else { return };
                // what a person has written is not for a plugin to throw away
                if !self.kept.made.get(id).is_some_and(|v| v.contains(&p)) {
                    return self.wrong(
                        format!("{n} was not made by the plugin: it stays as it is"),
                        cx,
                    );
                }
                self.put_note(p, t, cx)
            }
            Act::Append(n, t) => {
                let Some(p) = place(&n) else { return };
                let was = if self.on.as_ref() == Some(&p) {
                    self.area.read(cx).text().to_string()
                } else if p.exists() {
                    match std::fs::read_to_string(&p) {
                        Ok(t) => t,
                        Err(e) => return self.wrong(format!("{n}: {e}"), cx),
                    }
                } else {
                    String::new()
                };
                let gap = if was.is_empty() || was.ends_with('\n') {
                    ""
                } else {
                    "\n"
                };
                self.put_note(p, format!("{was}{gap}{t}"), cx)
            }
            Act::Open(..) => {}
        }
    }
    fn put_note(&mut self, p: PathBuf, t: String, cx: &mut Context<Self>) {
        if self.on.as_ref() == Some(&p) {
            return self.area.update(cx, |a, cx| a.replace(&t, cx));
        }
        match write(&p, &t) {
            Ok(at) => self.known(&p, at, t, cx),
            Err(e) => self.wrong(e.to_string(), cx),
        }
    }
}

/// other machines and earlier versions
impl Notes {
    pub fn synced(&self) -> bool {
        self.kept.synced.contains(&self.dir)
    }
    pub fn ask_state(&mut self, cx: &mut Context<Self>) {
        let d = self.dir.clone();
        later(
            cx,
            move || (sync::state(&d), d),
            |s: &mut Self, (x, d), cx| {
                if d != s.dir {
                    return;
                }
                let a = x.address.clone().unwrap_or_default();
                if s.step.state.address != x.address {
                    s.address.update(cx, |i, cx| i.set(&a, cx))
                }
                s.step.state = x
            },
        )
    }
    /// from now on; without an address only the versions are kept
    pub fn begin_sync(&mut self, cx: &mut Context<Self>) {
        if self.step.busy {
            return;
        }
        let to = self.address.read(cx).text().trim().to_string();
        let d = self.dir.clone();
        self.step.busy = true;
        later(
            cx,
            move || {
                let r = sync::begin(&d, (!to.is_empty()).then_some(to.as_str()));
                (r, d)
            },
            |s: &mut Self, (r, d), cx| {
                s.step.busy = false;
                match r {
                    Ok(()) => {
                        if !s.kept.synced.contains(&d) {
                            s.kept.synced.push(d);
                            s.kept.write()
                        }
                        s.sync(true, false, cx)
                    }
                    Err(e) => {
                        s.step.trouble = Some(e.to_string());
                        s.wrong(e.to_string(), cx)
                    }
                }
            },
        );
        cx.notify()
    }
    pub fn end_sync(&mut self, cx: &mut Context<Self>) {
        let d = self.dir.clone();
        self.kept.synced.retain(|x| *x != d);
        self.kept.write();
        self.step.trouble = None;
        cx.notify()
    }
    fn maybe_sync(&mut self, cx: &mut Context<Self>) {
        let s = &self.step;
        // soon after the last word, and now and then for the words of others
        let due = match s.tried {
            None => true,
            Some(t) => {
                let ago = t.elapsed().as_secs();
                s.fresh && s.wrote.elapsed().as_secs() > 15 && ago > 30 || ago > 240
            }
        };
        if self.synced() && !s.busy && !self.dirty && due {
            self.sync(false, false, cx)
        }
    }
    /// `loud`: somebody waits for the answer; `sure`: also when most notes are gone
    pub fn sync(&mut self, loud: bool, sure: bool, cx: &mut Context<Self>) {
        self.save(cx);
        if self.step.busy || self.dirty {
            return;
        }
        (self.step.busy, self.step.fresh, self.step.tried) = (true, false, Some(Instant::now()));
        let d = self.dir.clone();
        later(
            cx,
            move || {
                let r = sync::sync(&d, sure);
                let v = matches!(&r, Ok(x) if x.got > 0).then(|| read(&d));
                (r, v, d)
            },
            move |s: &mut Self, (r, v, d), cx| {
                s.step.busy = false;
                if d != s.dir {
                    return;
                }
                if let Some(v) = v {
                    let fresh = s.step.fresh;
                    s.look(d, v, cx);
                    s.step.fresh = fresh
                }
                match r {
                    Ok(x) => {
                        s.step.trouble = None;
                        if !x.twice.is_empty() {
                            s.wrong(
                                format!(
                                    "changed on two machines, both versions are kept: {}",
                                    x.twice.join(", ")
                                ),
                                cx,
                            )
                        } else if loud {
                            s.say(
                                if x.sent + x.got == 0 {
                                    "everything is in step".into()
                                } else {
                                    format!("{} sent, {} came", plural(x.sent, "file"), x.got)
                                },
                                "check",
                                cx,
                            )
                        }
                    }
                    Err(e) => {
                        s.step.fresh = true;
                        s.step.trouble = Some(e.to_string());
                        match e {
                            sync::Trouble::Gone(n) if loud => s.ask(
                                "Most of the notes are gone",
                                &format!("{n} files are not in the folder any more. If they go away on the other machines too, only the earlier versions keep them."),
                                "they shall go",
                                true,
                                |s, _, cx| s.sync(true, true, cx),
                                cx,
                            ),
                            e if loud => s.wrong(e.to_string(), cx),
                            _ => {}
                        }
                    }
                }
                s.ask_state(cx);
                if s.view == View::Versions {
                    s.ask_versions(cx)
                }
            },
        );
        cx.notify()
    }

    fn ask_versions(&mut self, cx: &mut Context<Self>) {
        (self.versions, self.version) = (vec![], None);
        let Some(p) = self.on.clone() else { return };
        let d = self.dir.clone();
        later(
            cx,
            move || (sync::versions(&d, &p), p),
            |s: &mut Self, (v, p), cx| {
                if s.on.as_ref() == Some(&p) {
                    s.versions = v;
                    s.show_version(0, cx)
                }
            },
        )
    }
    pub fn show_version(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(v) = self.versions.get(i).cloned() else {
            return;
        };
        let d = self.dir.clone();
        later(
            cx,
            move || (sync::version(&d, &v), v),
            move |s: &mut Self, (r, v), cx| {
                if s.versions.get(i) != Some(&v) {
                    return;
                }
                match r {
                    Ok(t) => s.version = Some((i, t)),
                    Err(e) => s.wrong(e, cx),
                }
            },
        )
    }
    /// the text of then in the note of now; ctrl z takes it back
    pub fn restore(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, t)) = self.version.take() {
            self.look_at(View::Note, w, cx);
            self.area.update(cx, |a, cx| a.replace(&t, cx));
            self.say(
                "the earlier version is back, ctrl z undoes it",
                "history",
                cx,
            )
        }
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
                                .on_click(cx.listener(move |s, _, w, cx| {
                                    s.show_note(p.clone(), None, w, cx)
                                }))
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
        let mut dirs = self.kept.folders();
        if !dirs.contains(&self.dir) {
            dirs.push(self.dir.clone())
        }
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
                            chip(
                                ("dir", i),
                                &p.file_name().unwrap_or_default().to_string_lossy(),
                                p == self.dir,
                                &t,
                            )
                            .on_click(cx.listener(move |s, _, w, cx| s.go(p.clone(), w, cx)))
                        }))
                    }),
            );
        let words = self.area.read(cx).text().split_whitespace().count();
        let there = self.on.is_some() && self.view == View::Note;
        let beside = there && !self.kept.plain && wide > 900.;
        let aside_w = glide(key("aside"), if beside { 236. } else { 0. }, 300., 0.);
        let aside = (aside_w > 1.).then(|| aside::view(self, &t, cx));
        let names = there.then(|| self.names_box(window, &t, cx)).flatten();
        let other = match self.view {
            View::Note => None,
            View::Graph => Some(graph::view(self, &t, cx)),
            View::Plugins => Some(pages::plugins(self, &t, cx)),
            View::Sync => Some(pages::sync(self, &t, cx)),
            View::Versions => Some(pages::versions(self, &t, cx)),
        };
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
                if let Some(x) = other {
                    d.child(x)
                } else if there {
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
                            .capture_key_down(cx.listener(Self::names_key))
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
        let above = palette::view(self, window, &t, cx);
        let body = div()
            .size_full()
            .relative()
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
            .child(page)
            .when_some(aside, |d, x| {
                d.child(
                    div()
                        .flex_none()
                        .w(px(aside_w))
                        .h_full()
                        .overflow_hidden()
                        .child(x),
                )
            })
            .children(names)
            .children(above);
        let on = |v: View| self.view == v;
        let turn_to = |id: &'static str, sign: &str, v: View, cx: &mut Context<Self>| {
            round(id, sign, 34., on(v), &t)
                .on_click(cx.listener(move |s, _, w, cx| {
                    let v = if s.view == v { View::Note } else { v };
                    s.look_at(v, w, cx)
                }))
                .into_any_element()
        };
        let sign = if self.step.trouble.is_some() {
            "alert-triangle"
        } else if self.step.busy {
            "refresh"
        } else {
            "cloud"
        };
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
            turn_to("to-graph", "network", View::Graph, cx),
            turn_to("to-sync", sign, View::Sync, cx),
            turn_to("to-plugins", "apps", View::Plugins, cx),
            round("to-links", "layout-sidebar-right", 34., false, &t)
                .on_click(cx.listener(|s, _, _, cx| {
                    s.kept.plain = !s.kept.plain;
                    s.kept.write();
                    cx.notify()
                }))
                .into_any_element(),
            round("to-commands", "command", 34., false, &t)
                .on_click(cx.listener(|s, _, w, cx| palette::open(s, w, cx)))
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
