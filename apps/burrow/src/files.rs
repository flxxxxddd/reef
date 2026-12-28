//! the window: what it shows and what it does. How it is drawn is in view.rs and dialogs.rs
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use gpui::*;
use notify::Watcher;

use crate::apps;
use crate::archive::{self, Trouble};
use crate::clip::{self, Held};
use crate::cmd::{self, Cmd};
use crate::dialogs::Dialog;
use crate::input::{Input, InputEvent};
use crate::model::{self, Entry, GroupBy, Item, Kind, SortBy, View, home};
use crate::ops::{self, Event, Job, State, Step, Task as Work, engine};
use crate::places;
use crate::quick::Quick;
use crate::settings::{self, Look, Memory, Settings};
use crate::theme::Theme;
pub use coral::off;

pub struct Conf(pub Settings);
impl Global for Conf {}
pub struct Mem(pub Memory);
impl Global for Mem {}

pub fn conf(cx: &App) -> &Settings {
    &cx.global::<Conf>().0
}

pub fn set_conf(cx: &mut App, f: impl FnOnce(&mut Settings)) {
    f(&mut cx.global_mut::<Conf>().0);
    let s = conf(cx).clone();
    crate::motion::wear(s.style());
    if !cfg!(test) {
        settings::write(&settings::settings_file(), &s)
    }
}

pub fn set_mem(cx: &mut App, f: impl FnOnce(&mut Memory)) {
    f(&mut cx.global_mut::<Mem>().0);
    let m = cx.global::<Mem>().0.clone();
    if !cfg!(test) {
        settings::write(&settings::memory_file(), &m)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    Dir(PathBuf),
    Trash,
    Recent,
    Tag(String),
    Search {
        root: PathBuf,
        text: String,
        inside: bool,
    },
    Archive {
        file: PathBuf,
        inner: String,
    },
}

impl Place {
    pub fn title(&self) -> String {
        match self {
            Place::Dir(d) if *d == home() => "home".into(),
            Place::Dir(d)
                if d.starts_with("/run")
                    && let Some((r, n)) = places::root_of(d)
                    && r == *d =>
            {
                n
            }
            Place::Dir(d) => d
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "system".into()),
            Place::Trash => "trash".into(),
            Place::Recent => "recent".into(),
            Place::Tag(t) => t.clone(),
            Place::Search { text, .. } => format!("search: {text}"),
            Place::Archive { file, inner } => inner
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    file.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                }),
        }
    }
    pub fn icon(&self) -> &'static str {
        match self {
            Place::Dir(d) if *d == home() => "home",
            Place::Dir(d) if d == Path::new("/") => "device-desktop",
            Place::Dir(_) => "folder",
            Place::Trash => "trash",
            Place::Recent => "history",
            Place::Tag(_) => "tag",
            Place::Search { .. } => "search",
            Place::Archive { .. } => "archive",
        }
    }
    pub fn dir(&self) -> Option<&Path> {
        if let Place::Dir(d) = self {
            Some(d)
        } else {
            None
        }
    }
}

#[derive(Clone, Debug)]
pub struct Row {
    pub ix: usize,
    pub depth: usize,
    pub head: Option<String>,
}

pub struct Pane {
    pub id: u64,
    pub at: Place,
    pub back: Vec<Place>,
    pub ahead: Vec<Place>,
    pub all: Vec<Item>,
    /// what is seen, in its order
    pub order: Vec<Item>,
    pub depth: Vec<usize>,
    /// lines of a list: files and heads of groups
    pub rows: Vec<Row>,
    pub hidden: usize,
    pub sel: HashSet<PathBuf>,
    pub cursor: Option<usize>,
    pub anchor: Option<usize>,
    pub look: Look,
    pub filter: String,
    pub loading: bool,
    pub error: Option<String>,
    pub scroll: UniformListScrollHandle,
    pub cols: usize,
    pub open: BTreeSet<PathBuf>,
    pub kids: HashMap<PathBuf, Vec<Item>>,
    /// columns: folders above, and what the chosen folder holds
    pub above: Vec<(PathBuf, Vec<Item>, UniformListScrollHandle)>,
    pub peek: Option<(PathBuf, Vec<Item>, UniformListScrollHandle)>,
    pub members: Option<Arc<Vec<archive::Member>>>,
    pub password: Option<String>,
    pub bounds: Rc<std::cell::Cell<Bounds<Pixels>>>,
    pub space: Option<(u64, u64)>,
    pub shown_at: Instant,
    /// when its files came, and from which side: deeper is from the right
    pub landed: Instant,
    pub way: f32,
    restore: Option<f32>,
    generation: u64,
    stop: Arc<AtomicBool>,
    watch: Option<notify::RecommendedWatcher>,
    want: Option<Vec<PathBuf>>,
    scrolls: HashMap<String, (Option<PathBuf>, f32)>,
}

pub struct Tab {
    pub id: u64,
    pub panes: Vec<Pane>,
    pub on: usize,
}

#[derive(Clone)]
pub struct Drag {
    pub paths: Vec<PathBuf>,
    pub first: Item,
}

pub struct Rubber {
    pub pane: u64,
    pub start: Point<Pixels>,
    pub now: Point<Pixels>,
    pub base: HashSet<PathBuf>,
    pub moved: bool,
}

type Act = coral::menu::Act<Files>;
pub type MenuItem = coral::menu::MenuItem<Files>;
pub type Menu = coral::menu::Menu<Files>;
impl coral::menu::Menus for Files {
    fn menu(&mut self) -> &mut Option<Menu> {
        &mut self.menu
    }
}

#[derive(Clone)]
pub struct Toast {
    pub id: u64,
    pub text: String,
    pub icon: &'static str,
    pub bad: bool,
    pub act: Option<(String, Act)>,
    pub gone: bool,
}

pub struct Palette {
    pub input: Entity<Input>,
    pub cursor: usize,
    pub scroll: UniformListScrollHandle,
    pub _sub: Subscription,
}

#[derive(Default, Clone)]
pub struct Side {
    pub disks: Vec<places::Disk>,
    pub phones: Vec<places::Phone>,
    pub peers: Vec<places::Peer>,
    pub mounted: Vec<places::Mounted>,
    pub trash: usize,
    pub busy: HashSet<String>,
}

pub struct Files {
    pub focus: FocusHandle,
    pub tabs: Vec<Tab>,
    pub tab: usize,
    next: u64,
    closed: Vec<Place>,
    pub side: Side,
    pub menu: Option<Menu>,
    pub dialog: Option<Dialog>,
    /// closed, but still on its way out
    pub leaving: Option<(Dialog, Instant)>,
    pub palette: Option<Palette>,
    pub quick: Option<Quick>,
    pub toasts: Vec<Toast>,
    pub rename: Option<(PathBuf, Entity<Input>, Subscription)>,
    pub path_edit: Option<(Entity<Input>, Vec<PathBuf>, usize, Subscription)>,
    pub filter: Option<(u64, Entity<Input>, Subscription)>,
    pub search: Option<(Entity<Input>, bool, Subscription)>,
    pub rubber: Option<Rubber>,
    pub counts: HashMap<PathBuf, usize>,
    pub cutting: HashSet<PathBuf>,
    pub jobs_open: bool,
    pub asking: Option<Arc<Job>>,
    pub ask_all: bool,
    mine: HashSet<u64>,
    typed: (String, Instant),
    pub hover: Option<(PathBuf, Instant)>,
    pub resize: Option<(&'static str, f32, f32)>,
    pub picker: Option<crate::picker::Picker>,
    pub inspect: Option<(PathBuf, i64, crate::preview::Preview)>,
    pub inspect_for: Option<(PathBuf, i64)>,
    pub sizes: HashMap<PathBuf, (u64, u64, u64, bool)>,
    pub key_help: SharedString,
    changes: async_channel::Sender<u64>,
    ticking: bool,
    pub thumb_drag: Option<(u64, f32)>,
    pub zoom_at: Rc<std::cell::Cell<Bounds<Pixels>>>,
    _subs: Vec<Subscription>,
    _tasks: Vec<gpui::Task<()>>,
}

impl Pane {
    fn new(id: u64, at: Place, look: Look) -> Pane {
        Pane {
            id,
            at,
            back: vec![],
            ahead: vec![],
            all: vec![],
            order: vec![],
            depth: vec![],
            rows: vec![],
            hidden: 0,
            sel: HashSet::new(),
            cursor: None,
            anchor: None,
            look,
            filter: String::new(),
            loading: true,
            error: None,
            scroll: UniformListScrollHandle::new(),
            cols: 1,
            open: BTreeSet::new(),
            kids: HashMap::new(),
            above: vec![],
            peek: None,
            members: None,
            password: None,
            bounds: Rc::new(std::cell::Cell::new(Bounds::default())),
            space: None,
            shown_at: Instant::now(),
            landed: Instant::now(),
            way: 0.,
            restore: None,
            generation: 0,
            stop: Arc::default(),
            watch: None,
            want: None,
            scrolls: HashMap::new(),
        }
    }

    pub fn grid(&self) -> bool {
        self.look.view == View::Grid
    }

    pub fn picked(&self) -> Vec<Item> {
        self.order
            .iter()
            .filter(|e| self.sel.contains(&e.path))
            .cloned()
            .collect()
    }

    /// a place where files can be put
    pub fn here(&self) -> Option<PathBuf> {
        self.at.dir().map(Path::to_path_buf)
    }

    /// the same as before, seen anew: filter, order, groups, open branches
    pub fn arrange(&mut self, s: &Settings, allowed: &dyn Fn(&Entry) -> bool) {
        let flat = matches!(self.at, Place::Recent);
        let f = self.filter.to_lowercase();
        let show = s.hidden || matches!(self.at, Place::Trash | Place::Search { .. });
        let mut hidden = 0;
        let mut v: Vec<Item> = self
            .all
            .iter()
            .filter(|e| {
                if e.hidden && !show {
                    hidden += 1;
                    return false;
                }
                (f.is_empty() || e.name.to_lowercase().contains(&f)) && allowed(e)
            })
            .cloned()
            .collect();
        self.hidden = hidden;
        if !flat {
            model::sort(&mut v, self.look.sort, self.look.desc, s.dirs_first)
        }
        let keep = self
            .cursor
            .and_then(|c| self.order.get(c))
            .map(|e| e.path.clone());
        let anchor = self
            .anchor
            .and_then(|c| self.order.get(c))
            .map(|e| e.path.clone());
        self.order.clear();
        self.depth.clear();
        self.rows.clear();
        if self.look.view == View::Tree {
            fn walk(
                p: &mut Pane,
                v: Vec<Item>,
                d: usize,
                s: &Settings,
                allowed: &dyn Fn(&Entry) -> bool,
            ) {
                for e in v {
                    let kids = (e.dir && p.open.contains(&e.path))
                        .then(|| p.kids.get(&e.path).cloned())
                        .flatten();
                    p.order.push(e);
                    p.depth.push(d);
                    if let Some(k) = kids
                        && d < 24
                    {
                        let mut k: Vec<Item> = k
                            .into_iter()
                            .filter(|e| (s.hidden || !e.hidden) && allowed(e))
                            .collect();
                        model::sort(&mut k, p.look.sort, p.look.desc, s.dirs_first);
                        walk(p, k, d + 1, s, allowed);
                    }
                }
            }
            walk(self, v, 0, s, allowed);
            self.rows = (0..self.order.len())
                .map(|ix| Row {
                    ix,
                    depth: self.depth[ix],
                    head: None,
                })
                .collect();
        } else if self.look.group != GroupBy::None && self.look.view == View::List && !flat {
            let by = |e: &Item| match self.look.group {
                GroupBy::Type => {
                    if e.dir {
                        "folders".to_string()
                    } else {
                        format!("{}s", e.kind.label())
                    }
                }
                _ => model::date_group(e.mtime).to_string(),
            };
            let mut groups: Vec<(String, Vec<Item>)> = vec![];
            for e in v {
                let g = by(&e);
                match groups.iter_mut().find(|x| x.0 == g) {
                    Some(x) => x.1.push(e),
                    None => groups.push((g, vec![e])),
                }
            }
            if self.look.group == GroupBy::Date {
                groups.sort_by_key(|g| std::cmp::Reverse(g.1.iter().map(|e| e.mtime).max()))
            }
            for (g, v) in groups {
                self.rows.push(Row {
                    ix: usize::MAX,
                    depth: v.len(),
                    head: Some(g),
                });
                for e in v {
                    self.rows.push(Row {
                        ix: self.order.len(),
                        depth: 0,
                        head: None,
                    });
                    self.order.push(e);
                }
            }
        } else {
            self.rows = (0..v.len())
                .map(|ix| Row {
                    ix,
                    depth: 0,
                    head: None,
                })
                .collect();
            self.order = v;
        }
        let find = |p: Option<PathBuf>| p.and_then(|p| self.order.iter().position(|e| e.path == p));
        let (c, a) = (find(keep), find(anchor));
        self.cursor = c;
        self.anchor = a;
        let there: HashSet<&PathBuf> = self.order.iter().map(|e| &e.path).collect();
        self.sel.retain(|p| there.contains(p));
    }

    /// the line of the list where a file is
    pub fn row_of(&self, ix: usize) -> usize {
        if self.grid() {
            ix / self.cols.max(1)
        } else {
            self.rows.iter().position(|r| r.ix == ix).unwrap_or(0)
        }
    }

    pub fn reveal(&self, ix: usize) {
        self.scroll
            .scroll_to_item(self.row_of(ix), ScrollStrategy::Nearest)
    }
}

impl Files {
    pub fn new(
        at: Vec<Place>,
        select: Vec<PathBuf>,
        picker: Option<crate::picker::Picker>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Files {
        let (tx, rx) = async_channel::unbounded::<u64>();
        let mut s = Files {
            focus: cx.focus_handle(),
            tabs: vec![],
            tab: 0,
            next: 1,
            closed: vec![],
            side: Side::default(),
            menu: None,
            dialog: None,
            leaving: None,
            palette: None,
            quick: None,
            toasts: vec![],
            rename: None,
            path_edit: None,
            filter: None,
            search: None,
            rubber: None,
            counts: HashMap::new(),
            cutting: HashSet::new(),
            jobs_open: false,
            asking: None,
            ask_all: false,
            mine: HashSet::new(),
            typed: (String::new(), Instant::now()),
            hover: None,
            resize: None,
            picker,
            inspect: None,
            inspect_for: None,
            sizes: HashMap::new(),
            key_help: "".into(),
            changes: tx,
            ticking: false,
            thumb_drag: None,
            zoom_at: Default::default(),
            _subs: vec![],
            _tasks: vec![],
        };
        for p in at {
            s.add_tab(p, cx)
        }
        s.tab = 0;
        if !select.is_empty()
            && let Some(t) = s.tabs.first_mut()
        {
            t.panes[0].want = Some(select)
        }
        s._subs = vec![
            cx.observe_global::<Theme>(|_, cx| cx.notify()),
            coral::theme::follow(window, cx),
            cx.observe_global::<Conf>(|s, cx| {
                s.arrange_all(cx);
                cx.notify()
            }),
            cx.observe_window_activation(window, |s, w, cx| {
                if w.is_window_active() {
                    s.look_around(false, cx)
                }
            }),
        ];
        // a folder changed on the disk
        s._tasks.push(cx.spawn(async move |this, cx| {
            while let Ok(id) = rx.recv().await {
                let mut ids = HashSet::from([id]);
                cx.background_executor()
                    .timer(Duration::from_millis(90))
                    .await;
                while let Ok(i) = rx.try_recv() {
                    ids.insert(i);
                }
                if this
                    .update(cx, |s, cx| {
                        for i in ids {
                            s.load(i, true, cx)
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
        let ev = engine().listen();
        s._tasks.push(cx.spawn_in(window, async move |this, cx| {
            while let Ok(e) = ev.recv().await {
                if this.update_in(cx, |s, w, cx| s.event(e, w, cx)).is_err() {
                    break;
                }
            }
        }));
        // sticks and mounts come and go
        let (dtx, drx) = async_channel::unbounded::<()>();
        // not what is only read: `look_around` opens these folders itself, and would call itself for ever
        let mut dw = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
            if e.is_ok_and(|e| !matches!(e.kind, notify::EventKind::Access(_))) {
                dtx.try_send(()).ok();
            }
        })
        .ok();
        // only the folders of the mounts, never what is in them: a whole disk there takes seconds to walk
        let media = Path::new("/run/media");
        let mine = std::env::var_os("USER").map(|u| media.join(u));
        for p in [
            Some(Path::new("/dev/disk/by-uuid")),
            Some(media),
            mine.as_deref(),
        ] {
            if let (Some(w), Some(p)) = (&mut dw, p) {
                w.watch(p, notify::RecursiveMode::NonRecursive).ok();
            }
        }
        if let Some(w) = &mut dw {
            w.watch(
                &ops::home_trash().join("files"),
                notify::RecursiveMode::NonRecursive,
            )
            .ok();
        }
        s._tasks.push(cx.spawn(async move |this, cx| {
            let _keep = dw;
            while drx.recv().await.is_ok() {
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
                while drx.try_recv().is_ok() {}
                if this.update(cx, |s, cx| s.look_around(true, cx)).is_err() {
                    break;
                }
            }
        }));
        s.look_around(true, cx);
        window.focus(&s.focus, cx);
        s
    }

    pub fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    // ─── tabs and sides ───

    fn look_for(&self, at: &Place, cx: &App) -> Look {
        let c = conf(cx);
        let mut l = at
            .dir()
            .filter(|_| c.remember_folders)
            .and_then(|d| c.folders.get(d))
            .cloned()
            .unwrap_or_else(|| c.look.clone());
        if self.picker.is_some() && l.view == View::Columns {
            l.view = View::List
        }
        if matches!(at, Place::Search { .. } | Place::Recent) && l.view != View::Grid {
            l.view = View::List
        }
        if matches!(at, Place::Search { .. }) {
            l.view = View::List
        }
        l
    }

    pub fn add_tab(&mut self, at: Place, cx: &mut Context<Self>) {
        let (t, p) = (self.id(), self.id());
        let pane = Pane::new(p, at.clone(), self.look_for(&at, cx));
        let i = if self.tabs.is_empty() {
            0
        } else {
            self.tab + 1
        };
        self.tabs.insert(
            i,
            Tab {
                id: t,
                panes: vec![pane],
                on: 0,
            },
        );
        self.tab = i;
        self.load(p, false, cx);
        self.remember_tabs(cx);
        cx.notify();
    }

    pub fn close_tab(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if i >= self.tabs.len() {
            return;
        }
        if self.tabs.len() == 1 {
            self.close(window, cx);
            return;
        }
        let t = self.tabs.remove(i);
        for p in &t.panes {
            p.stop.store(true, Relaxed)
        }
        self.closed.push(t.panes[t.on].at.clone());
        if self.tab > i || self.tab >= self.tabs.len() {
            self.tab = self.tab.saturating_sub(1)
        }
        self.remember_tabs(cx);
        cx.notify();
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.is_some() {
            self.pick_cancel(window, cx);
            return;
        }
        window.remove_window();
    }

    fn remember_tabs(&mut self, cx: &mut Context<Self>) {
        if self.picker.is_some() || !conf(cx).restore_tabs {
            return;
        }
        let v = self
            .tabs
            .iter()
            .filter_map(|t| t.panes[t.on].here())
            .collect();
        set_mem(cx, |m| m.tabs = v);
    }

    pub fn pane(&self) -> &Pane {
        let t = &self.tabs[self.tab];
        &t.panes[t.on]
    }
    pub fn pane_mut(&mut self) -> &mut Pane {
        let t = &mut self.tabs[self.tab];
        &mut t.panes[t.on]
    }
    pub fn find(&mut self, id: u64) -> Option<&mut Pane> {
        self.tabs
            .iter_mut()
            .flat_map(|t| &mut t.panes)
            .find(|p| p.id == id)
    }
    pub fn other(&self) -> Option<&Pane> {
        let t = &self.tabs[self.tab];
        (t.panes.len() == 2).then(|| &t.panes[1 - t.on])
    }

    pub fn activate(&mut self, id: u64, cx: &mut Context<Self>) {
        let t = &mut self.tabs[self.tab];
        if let Some(i) = t.panes.iter().position(|p| p.id == id)
            && t.on != i
        {
            t.on = i;
            cx.notify()
        }
    }

    fn split(&mut self, at: Option<Place>, cx: &mut Context<Self>) {
        if self.tabs[self.tab].panes.len() == 2 {
            let t = &mut self.tabs[self.tab];
            match at {
                // the side that is not looked at goes
                None => {
                    let k = 1 - t.on;
                    t.panes.remove(k).stop.store(true, Relaxed);
                    t.on = 0;
                    cx.notify()
                }
                Some(p) => {
                    let id = t.panes[1 - t.on].id;
                    self.go_in(id, p, cx)
                }
            }
            return;
        }
        let at = at.unwrap_or_else(|| self.pane().at.clone());
        let id = self.id();
        let p = Pane::new(id, at.clone(), self.look_for(&at, cx));
        self.tabs[self.tab].panes.push(p);
        self.load(id, false, cx);
        cx.notify();
    }

    // ─── places ───

    pub fn go(&mut self, to: Place, cx: &mut Context<Self>) {
        let id = self.pane().id;
        self.go_in(id, to, cx)
    }

    pub fn go_in(&mut self, id: u64, to: Place, cx: &mut Context<Self>) {
        let mut look = self.look_for(&to, cx);
        let own = to.dir().is_some_and(|d| conf(cx).folders.contains_key(d));
        let Some(p) = self.find(id) else { return };
        if p.at == to {
            self.load(id, true, cx);
            return;
        }
        // deeper things look as the folder they are in; the columns stay columns along the way
        if let (Some(a), Some(b)) = (p.at.dir(), to.dir()) {
            let columns = p.look.view == View::Columns;
            if b.starts_with(a) && (columns || !own) || a.starts_with(b) && columns {
                look = p.look.clone()
            }
        }
        let old = std::mem::replace(&mut p.at, to.clone());
        // coming up, the folder we were in is the chosen one
        if let (Some(a), Some(b)) = (old.dir(), to.dir())
            && a.starts_with(b)
        {
            let child = b.join(a.strip_prefix(b).unwrap().components().next().unwrap());
            p.want = Some(vec![child]);
        }
        if let (Place::Archive { file, inner }, Place::Dir(_)) = (&old, &to)
            && inner.is_empty()
        {
            p.want = Some(vec![file.clone()])
        }
        p.way = match (old.dir(), to.dir()) {
            (Some(a), Some(b)) if a.starts_with(b) => -1.,
            (Some(a), Some(b)) if b.starts_with(a) => 1.,
            _ => 0.,
        };
        if let (Place::Archive { inner: a, .. }, Place::Archive { inner: b, .. }) = (&old, &to) {
            p.way = if a.len() > b.len() { -1. } else { 1. }
        }
        p.restore = None;
        Self::keep_scroll(p, &old);
        if !matches!(old, Place::Search { .. }) || !matches!(to, Place::Search { .. }) {
            p.back.push(old);
        }
        p.ahead.clear();
        Self::arrive(p, look);
        self.after_go(id, to, cx);
    }

    fn keep_scroll(p: &mut Pane, old: &Place) {
        let y = f32::from(p.scroll.0.borrow().base_handle.offset().y);
        let c = p
            .cursor
            .and_then(|c| p.order.get(c))
            .map(|e| e.path.clone());
        p.scrolls.insert(format!("{old:?}"), (c, y));
    }

    fn arrive(p: &mut Pane, look: Look) {
        p.look = look;
        // the files of the last place must not be there to click on while the new ones are read
        p.all.clear();
        p.order.clear();
        p.depth.clear();
        p.rows.clear();
        p.hidden = 0;
        p.space = None;
        p.sel.clear();
        p.cursor = None;
        p.anchor = None;
        p.filter.clear();
        p.open.clear();
        p.kids.clear();
        p.peek = None;
        p.error = None;
        p.loading = true;
        p.scroll = UniformListScrollHandle::new();
        p.shown_at = Instant::now();
        p.landed = Instant::now();
    }

    fn after_go(&mut self, id: u64, to: Place, cx: &mut Context<Self>) {
        if self.filter.as_ref().is_some_and(|f| f.0 == id) {
            self.filter = None
        }
        self.rename = None;
        self.path_edit = None;
        if !matches!(to, Place::Search { .. }) {
            self.search = None
        }
        if let Place::Dir(d) = &to
            && self.picker.is_none()
        {
            let d = d.clone();
            set_mem(cx, |m| {
                m.visited.retain(|v| *v != d);
                m.visited.insert(0, d);
                m.visited.truncate(200)
            });
        }
        self.load(id, false, cx);
        self.remember_tabs(cx);
        cx.notify();
    }

    fn history(&mut self, ahead: bool, cx: &mut Context<Self>) {
        let id = self.pane().id;
        let p = self.pane_mut();
        let Some(to) = (if ahead { p.ahead.pop() } else { p.back.pop() }) else {
            return;
        };
        let old = std::mem::replace(&mut p.at, to.clone());
        Self::keep_scroll(p, &old);
        if ahead {
            p.back.push(old)
        } else {
            p.ahead.push(old)
        }
        let look = self.look_for(&to, cx);
        let p = self.pane_mut();
        Self::arrive(p, look);
        p.way = if ahead { 1. } else { -1. };
        p.want = None;
        if let Some((c, y)) = p.scrolls.get(&format!("{to:?}")).cloned() {
            p.want = c.map(|c| vec![c]);
            p.restore = Some(y)
        }
        self.after_go(id, to, cx);
    }

    pub fn above(&self) -> Option<Place> {
        match &self.pane().at {
            Place::Dir(d) => d.parent().map(|p| Place::Dir(p.into())),
            Place::Archive { file, inner } if inner.is_empty() => {
                file.parent().map(|p| Place::Dir(p.into()))
            }
            Place::Archive { file, inner } => Some(Place::Archive {
                file: file.clone(),
                inner: inner
                    .rsplit_once('/')
                    .map(|(a, _)| a.to_string())
                    .unwrap_or_default(),
            }),
            Place::Search { root, .. } => Some(Place::Dir(root.clone())),
            _ => Some(Place::Dir(home())),
        }
    }

    /// reads the place of a side; quietly when only something changed in it
    pub fn load(&mut self, id: u64, quiet: bool, cx: &mut Context<Self>) {
        let changes = self.changes.clone();
        let Some(p) = self.find(id) else { return };
        p.generation += 1;
        let generation = p.generation;
        p.stop.store(true, Relaxed);
        p.stop = Arc::default();
        let stop = p.stop.clone();
        if !quiet {
            p.loading = true
        }
        let at = p.at.clone();
        if let Place::Search { root, text, inside } = &at {
            if quiet {
                return;
            }
            p.all.clear();
            p.watch = None;
            let q = crate::search::Query::parse(text, *inside, conf(cx).hidden);
            let rx = crate::search::run(root.clone(), q, stop);
            self.arrange_one(id, cx);
            cx.spawn(async move |this, cx| {
                while let Ok(mut v) = rx.recv().await {
                    while let Ok(m) = rx.try_recv() {
                        v.extend(m)
                    }
                    let ok = this.update(cx, |s, cx| {
                        let Some(p) = s.find(id).filter(|p| p.generation == generation) else {
                            return false;
                        };
                        p.all.extend(v);
                        s.arrange_one(id, cx);
                        true
                    });
                    if !matches!(ok, Ok(true)) {
                        return;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(60))
                        .await;
                }
                this.update(cx, |s, cx| {
                    if let Some(p) = s.find(id).filter(|p| p.generation == generation) {
                        p.loading = false
                    }
                    cx.notify()
                })
                .ok();
            })
            .detach();
            return;
        }
        if let Place::Archive { file, inner } = &at
            && let Some(m) = &p.members
            && p.above.first().is_some_and(|a| a.0 == *file)
        {
            p.all = archive::folder(file, m, inner);
            p.loading = false;
            p.landed = Instant::now();
            self.arrange_one(id, cx);
            self.arrived(id, cx);
            return;
        }
        let open: Vec<PathBuf> = if p.look.view == View::Tree {
            p.open.iter().cloned().collect()
        } else {
            vec![]
        };
        let columns = p.look.view == View::Columns;
        let pw = p.password.clone();
        let tags = cx.global::<Mem>().0.tagged.clone();
        cx.spawn(async move |this, cx| {
            let a = at.clone();
            let got = off(move || {
                let mut watch = None;
                if let Place::Dir(d) = &a {
                    watch = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
                        if e.is_ok_and(|e| !matches!(e.kind, notify::EventKind::Access(_))) {
                            changes.try_send(id).ok();
                        }
                    })
                    .ok();
                    if let Some(w) = &mut watch {
                        for d in [d].into_iter().chain(&open) {
                            w.watch(d, notify::RecursiveMode::NonRecursive).ok();
                        }
                    }
                }
                let kids: Vec<_> = open
                    .into_iter()
                    .filter_map(|d| model::list(&d).ok().map(|v| (d, v)))
                    .collect();
                let (mut above, mut found) = (vec![], None);
                let r: Result<Vec<Item>, Trouble> = match &a {
                    Place::Dir(d) => {
                        if columns {
                            let top = model::home();
                            let mut u = if *d == top { None } else { d.parent() };
                            while let Some(x) = u.filter(|_| above.len() < 3) {
                                above.insert(
                                    0,
                                    (x.to_path_buf(), model::list(x).unwrap_or_default()),
                                );
                                u = if x == top { None } else { x.parent() }
                            }
                        }
                        model::list(d).map_err(|e| {
                            Trouble::Broken(match e.kind() {
                                std::io::ErrorKind::NotFound => "this folder is gone".into(),
                                std::io::ErrorKind::PermissionDenied => {
                                    "no permission to look inside".into()
                                }
                                _ => e.to_string(),
                            })
                        })
                    }
                    Place::Trash => Ok(ops::trashed()
                        .into_iter()
                        .filter_map(|(f, was, when)| {
                            let mut e = Entry::read(&f)?;
                            e.name = was.file_name()?.to_string_lossy().into_owned();
                            e.kind = if e.dir {
                                Kind::Folder
                            } else {
                                Kind::of(&e.name, e.mode)
                            };
                            e.hidden = false;
                            e.note = Some(format!("was in {}", model::tilde(was.parent()?)));
                            e.origin = Some(was);
                            e.btime = when;
                            Some(Arc::new(e))
                        })
                        .collect()),
                    Place::Recent => Ok(places::recent()
                        .into_iter()
                        .filter_map(|(p, t)| {
                            let mut e = Entry::read(&p)?;
                            e.note = Some(format!(
                                "{}  ·  {}",
                                model::date_text(t),
                                model::tilde(p.parent()?)
                            ));
                            e.hidden = false;
                            Some(Arc::new(e))
                        })
                        .collect()),
                    Place::Tag(t) => Ok(tags
                        .get(t)
                        .into_iter()
                        .flatten()
                        .filter_map(|p| {
                            let mut e = Entry::read(p)?;
                            if !e.tags.contains(t) {
                                return None;
                            }
                            e.note = Some(model::tilde(p.parent()?));
                            e.hidden = false;
                            Some(Arc::new(e))
                        })
                        .collect()),
                    Place::Archive { file, .. } => archive::members(file, pw.as_deref()).map(|m| {
                        above = vec![(file.clone(), vec![])];
                        found = Some(m);
                        vec![]
                    }),
                    Place::Search { .. } => Ok(vec![]),
                };
                let space = a.dir().and_then(places::space);
                (r, watch, kids, above, found, space)
            })
            .await;
            this.update(cx, |s, cx| {
                let (r, watch, kids, above, m, space) = got;
                let Some(p) = s.find(id).filter(|p| p.generation == generation) else {
                    return;
                };
                p.watch = watch;
                p.loading = false;
                if !quiet {
                    p.landed = Instant::now()
                }
                p.space = space;
                p.kids = kids.into_iter().collect();
                let old = std::mem::take(&mut p.above);
                p.above = above
                    .into_iter()
                    .map(|(d, v)| {
                        let h = old
                            .iter()
                            .find(|o| o.0 == d)
                            .map(|o| o.2.clone())
                            .unwrap_or_default();
                        (d, v, h)
                    })
                    .collect();
                match r {
                    Ok(v) => {
                        p.all = v;
                        p.error = None
                    }
                    Err(Trouble::Password) => {
                        p.all.clear();
                        p.error = Some("the archive is locked".into());
                        let again = p.password.is_some();
                        s.ask_password(id, again, cx);
                    }
                    Err(Trouble::Broken(e)) => {
                        p.all.clear();
                        p.error = Some(e)
                    }
                }
                if let (Some(p), Some(m)) = (s.find(id), m)
                    && let Place::Archive { file, inner } = &p.at
                {
                    p.all = archive::folder(file, &m, inner);
                    p.members = Some(Arc::new(m))
                }
                s.arrange_one(id, cx);
                s.arrived(id, cx);
            })
            .ok();
        })
        .detach();
    }

    fn arrived(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(p) = self.find(id) else { return };
        if let Some(w) = p.want.take() {
            let ix: Vec<usize> = w
                .iter()
                .filter_map(|w| p.order.iter().position(|e| e.path == *w))
                .collect();
            if ix.is_empty() && w.iter().any(|w| w.exists()) {
                // asked for before the disk told about it
                if p.at
                    .dir()
                    .is_some_and(|d| w.iter().any(|w| w.parent() == Some(d)))
                    && !p.all.iter().any(|e| w.contains(&e.path))
                {
                    p.want = Some(w)
                }
            } else if let Some(&f) = ix.first() {
                p.sel = ix.iter().map(|&i| p.order[i].path.clone()).collect();
                p.cursor = Some(f);
                p.anchor = Some(f);
                // where it was left, if that is known
                if let Some(y) = p.restore.take() {
                    p.scroll
                        .0
                        .borrow()
                        .base_handle
                        .set_offset(point(px(0.), px(y)))
                } else {
                    p.scroll.scroll_to_item(p.row_of(f), ScrollStrategy::Center)
                }
            }
        }
        if let Some(y) = self
            .find(id)
            .filter(|p| !p.loading)
            .and_then(|p| p.restore.take())
            && let Some(p) = self.find(id)
        {
            p.scroll
                .0
                .borrow()
                .base_handle
                .set_offset(point(px(0.), px(y)))
        }
        self.count_folders(id, cx);
        self.chosen(cx);
        cx.notify();
    }

    fn count_folders(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(p) = self.find(id) else { return };
        let Some(d) = p.at.dir() else { return };
        // a far disk answers slowly
        if d.to_string_lossy().contains("/gvfs/") {
            return;
        }
        let dirs: Vec<PathBuf> = p
            .order
            .iter()
            .filter(|e| e.dir && !e.broken)
            .map(|e| e.path.clone())
            .take(1500)
            .collect();
        if dirs.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let v = off(move || {
                dirs.into_iter()
                    .filter_map(|d| std::fs::read_dir(&d).ok().map(|r| (d, r.count())))
                    .collect::<Vec<_>>()
            })
            .await;
            this.update(cx, |s, cx| {
                if s.counts.len() > 20000 {
                    s.counts.clear()
                }
                s.counts.extend(v);
                cx.notify()
            })
            .ok();
        })
        .detach();
    }

    pub fn arrange_one(&mut self, id: u64, cx: &mut Context<Self>) {
        let c = conf(cx).clone();
        let pick = self.picker.as_ref().map(|p| p.gate());
        if let Some(p) = self.find(id) {
            p.arrange(&c, &|e| pick.as_ref().is_none_or(|g| g(e)))
        }
        cx.notify();
    }

    pub fn arrange_all(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self
            .tabs
            .iter()
            .flat_map(|t| t.panes.iter().map(|p| p.id))
            .collect();
        for i in ids {
            self.arrange_one(i, cx)
        }
    }

    /// disks, phones, other computers
    pub fn look_around(&mut self, all: bool, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let (d, m, n) = off(|| {
                (
                    places::disks(),
                    places::mounted(),
                    ops::trash_dirs()
                        .iter()
                        .filter_map(|d| std::fs::read_dir(d.join("files")).ok())
                        .map(|r| r.count())
                        .sum(),
                )
            })
            .await;
            this.update(cx, |s, cx| {
                s.side.disks = d;
                s.side.mounted = m;
                s.side.trash = n;
                cx.notify()
            })
            .ok();
            if !all {
                return;
            }
            let (ph, pe) = off(|| (places::phones(), places::peers())).await;
            this.update(cx, |s, cx| {
                s.side.phones = ph;
                s.side.peers = pe;
                cx.notify()
            })
            .ok();
        })
        .detach();
    }

    // ─── choosing ───

    /// the chosen changed: the side panel, the columns and the dialog follow
    pub fn chosen(&mut self, cx: &mut Context<Self>) {
        let id = self.pane().id;
        let p = self.pane_mut();
        let one = p
            .cursor
            .and_then(|c| p.order.get(c))
            .filter(|e| p.sel.len() == 1 && p.sel.contains(&e.path))
            .cloned();
        if p.look.view == View::Columns {
            match &one {
                Some(e) if e.dir && p.peek.as_ref().is_none_or(|k| k.0 != e.path) => {
                    let d = e.path.clone();
                    p.peek = None;
                    let hidden = conf(cx).hidden;
                    cx.spawn(async move |this, cx| {
                        let (k, v) = off(move || {
                            let mut v = model::list(&d).unwrap_or_default();
                            v.retain(|e| hidden || !e.hidden);
                            model::sort(&mut v, SortBy::Name, false, true);
                            (d, v)
                        })
                        .await;
                        this.update(cx, |s, cx| {
                            if let Some(p) = s.find(id)
                                && p.sel.contains(&k)
                            {
                                p.peek = Some((k, v, UniformListScrollHandle::new()));
                                cx.notify()
                            }
                        })
                        .ok();
                    })
                    .detach();
                }
                Some(e) if e.dir => {}
                _ => p.peek = None,
            }
        }
        self.inspect(cx);
        self.pick_follow(cx);
        if self.quick.is_some()
            && let Some(e) = one
        {
            self.quick_show(e, cx)
        }
        cx.notify();
    }

    fn inspect(&mut self, cx: &mut Context<Self>) {
        let columns = self.pane().look.view == View::Columns;
        if !conf(cx).inspector && !columns || self.picker.is_some() {
            return;
        }
        let v = self.pane().picked();
        let [e] = &v[..] else {
            self.inspect_for = None;
            return;
        };
        let key = (e.path.clone(), e.mtime);
        if self.inspect_for.as_ref() == Some(&key) {
            return;
        }
        self.inspect_for = Some(key.clone());
        let (e, wave) = (e.clone(), Self::wave(cx));
        cx.spawn(async move |this, cx| {
            // not for every file that the arrows run over
            cx.background_executor()
                .timer(Duration::from_millis(110))
                .await;
            if !this
                .read_with(cx, |s, _| s.inspect_for.as_ref() == Some(&key))
                .unwrap_or(false)
            {
                return;
            }
            let v = off(move || {
                if matches!(
                    e.kind,
                    Kind::Image | Kind::Vector | Kind::Video | Kind::Audio | Kind::Font
                ) || e.kind.textual()
                    || archive::opens(&e.path)
                {
                    crate::preview::build(&e, 640, &wave)
                } else {
                    crate::preview::Preview::Nothing(String::new())
                }
            })
            .await;
            this.update(cx, |s, cx| {
                if s.inspect_for.as_ref() == Some(&key) {
                    s.inspect = Some((key.0, key.1, v));
                    cx.notify()
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn wave(cx: &App) -> String {
        let c = Rgba::from(cx.global::<Theme>().accent);
        format!(
            "#{:02x}{:02x}{:02x}",
            (c.r * 255.) as u8,
            (c.g * 255.) as u8,
            (c.b * 255.) as u8
        )
    }

    pub fn click(&mut self, id: u64, ix: usize, m: Modifiers, cx: &mut Context<Self>) {
        self.activate(id, cx);
        let many = self.picker.as_ref().is_none_or(|p| p.many());
        let p = self.pane_mut();
        let Some(e) = p.order.get(ix).cloned() else {
            return;
        };
        if m.shift && many {
            let a = p.anchor.or(p.cursor).unwrap_or(ix);
            if !m.control {
                p.sel.clear()
            }
            for i in a.min(ix)..=a.max(ix) {
                p.sel.insert(p.order[i].path.clone());
            }
            p.anchor = Some(a);
        } else if m.control && many {
            if !p.sel.remove(&e.path) {
                p.sel.insert(e.path.clone());
            }
            p.anchor = Some(ix);
        } else {
            p.sel = HashSet::from([e.path.clone()]);
            p.anchor = Some(ix);
        }
        p.cursor = Some(ix);
        self.chosen(cx);
    }

    pub fn select_only(&mut self, ix: usize, cx: &mut Context<Self>) {
        let id = self.pane().id;
        self.click(id, ix, Modifiers::default(), cx);
        self.pane().reveal(ix);
    }

    fn step(&mut self, by: isize, shift: bool, cx: &mut Context<Self>) {
        let n = self.pane().order.len();
        if n == 0 {
            return;
        }
        let c = self.pane().cursor;
        let to = match c {
            None => {
                if by > 0 {
                    0
                } else {
                    n - 1
                }
            }
            Some(c) => {
                let t = c as isize + by;
                // a row down from the last but one row ends at the last file
                if t < 0 {
                    if by == -1 { 0 } else { c }
                } else if t as usize >= n {
                    if by == 1 || (c / self.pane().cols.max(1)) == (n - 1) / self.pane().cols.max(1)
                    {
                        if by.abs() > 1 { c } else { n - 1 }
                    } else {
                        n - 1
                    }
                } else {
                    t as usize
                }
            }
        };
        let id = self.pane().id;
        self.click(
            id,
            to,
            Modifiers {
                shift,
                ..Default::default()
            },
            cx,
        );
        self.pane().reveal(to);
    }

    fn type_ahead(&mut self, t: &str, cx: &mut Context<Self>) {
        if self.typed.1.elapsed() > Duration::from_millis(900) {
            self.typed.0.clear()
        }
        self.typed.0.push_str(&t.to_lowercase());
        self.typed.1 = Instant::now();
        let w = self.typed.0.clone();
        let p = self.pane();
        let n = p.order.len();
        if n == 0 {
            return;
        }
        // the same letter again goes to the next one
        let same = w.chars().count() > 1 && w.chars().all(|c| w.starts_with(c));
        let (w, from) = if same {
            (
                w.chars().next().unwrap().to_string(),
                p.cursor.map_or(0, |c| c + 1),
            )
        } else {
            (w, p.cursor.unwrap_or(0))
        };
        let hit = (0..n)
            .map(|i| (i + from) % n)
            .find(|&i| p.order[i].name.to_lowercase().starts_with(&w))
            .or_else(|| (0..n).find(|&i| p.order[i].name.to_lowercase().contains(&w)));
        if let Some(i) = hit {
            self.select_only(i, cx)
        }
        self.key_help = self.typed.0.clone().into();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(950))
                .await;
            this.update(cx, |s, cx| {
                if s.typed.1.elapsed() > Duration::from_millis(900) {
                    s.key_help = "".into();
                    cx.notify()
                }
            })
            .ok();
        })
        .detach();
    }

    // ─── opening ───

    pub fn open_item(&mut self, e: Item, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.pane().id;
        if let Place::Archive { file, inner } = self.pane().at.clone() {
            let to = if inner.is_empty() {
                e.name.clone()
            } else {
                format!("{inner}/{}", e.name)
            };
            if e.dir {
                self.go(Place::Archive { file, inner: to }, cx)
            } else {
                self.open_from_archive(file, inner, to, cx)
            }
            return;
        }
        if matches!(self.pane().at, Place::Trash) {
            self.dialog(
                Dialog::ask(
                    "put it back?",
                    &format!(
                        "“{}” is in the trash. It opens after it is back in its folder.",
                        e.name
                    ),
                    "put back",
                    false,
                    Rc::new(|s, w, cx| s.run(Cmd::Restore, w, cx)),
                ),
                window,
                cx,
            );
            return;
        }
        if e.dir {
            self.go_in(id, Place::Dir(e.path.clone()), cx);
            return;
        }
        if self.picker.is_some() {
            self.pick_accept(window, cx);
            return;
        }
        let inside = archive::browses(&e.path);
        if inside {
            self.go_in(
                id,
                Place::Archive {
                    file: e.path.clone(),
                    inner: String::new(),
                },
                cx,
            );
            return;
        }
        self.launch(vec![e.path.clone()], cx);
    }

    pub fn launch(&mut self, v: Vec<PathBuf>, cx: &mut Context<Self>) {
        let term = conf(cx).terminal.clone();
        cx.spawn(async move |this, cx| {
            let f = v.clone();
            let r = off(move || {
                let r = apps::open(&f, &term);
                if r.is_ok() {
                    for p in f.iter().take(20) {
                        places::note_recent(p)
                    }
                }
                r
            })
            .await;
            this.update(cx, |s, cx| match r {
                Ok(()) => {}
                Err(e) => s.say(e, "alert-triangle", true, None, cx),
            })
            .ok();
        })
        .detach();
    }

    pub fn launch_with(&mut self, a: apps::App, v: Vec<PathBuf>, cx: &mut Context<Self>) {
        let term = conf(cx).terminal.clone();
        if let Err(e) = apps::run(&a, &v, &term) {
            self.say(format!("{}: {e}", a.name), "alert-triangle", true, None, cx)
        }
        std::thread::spawn(move || {
            for p in v.iter().take(20) {
                places::note_recent(p)
            }
        });
    }

    fn open_from_archive(
        &mut self,
        file: PathBuf,
        inner: String,
        member: String,
        cx: &mut Context<Self>,
    ) {
        let pw = self.pane().password.clone();
        let to = archive::shelf().join(format!("{}", jiff::Timestamp::now().as_millisecond()));
        std::fs::create_dir_all(&to).ok();
        let name = member.rsplit('/').next().unwrap_or("").to_string();
        let j = engine().run(Work::Pull {
            archive: file,
            members: vec![member],
            strip: inner,
            to: to.clone(),
            password: pw,
        });
        cx.spawn(async move |this, cx| {
            while matches!(j.state(), State::Waiting | State::Running) {
                cx.background_executor()
                    .timer(Duration::from_millis(20))
                    .await
            }
            if j.state() == State::Done {
                this.update(cx, |s, cx| s.launch(vec![to.join(name)], cx))
                    .ok();
            }
        })
        .detach();
    }

    // ─── work on files ───

    pub fn work(&mut self, t: Work, cx: &mut Context<Self>) -> Arc<Job> {
        let j = engine().run(t);
        self.mine.insert(j.id);
        cx.notify();
        j
    }

    fn event(&mut self, e: Event, window: &mut Window, cx: &mut Context<Self>) {
        match e {
            Event::Started => self.tick(cx),
            Event::Changed => self.look_for_question(window, cx),
            Event::Finished(j) => self.finished(j, window, cx),
        }
        cx.notify();
    }

    fn look_for_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking.is_some() {
            return;
        }
        let j = engine()
            .jobs
            .lock()
            .unwrap()
            .iter()
            .find(|j| self.mine.contains(&j.id) && j.ask.lock().unwrap().is_some())
            .cloned();
        if let Some(j) = j {
            self.asking = Some(j);
            self.ask_all = false;
            self.menu = None;
            window.focus(&self.focus, cx);
            cx.notify()
        }
    }

    pub fn answer(&mut self, a: ops::Answer, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(j) = self.asking.take() {
            j.reply(a, self.ask_all)
        }
        self.look_for_question(window, cx);
        cx.notify();
    }

    /// the bars move while something goes on
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.ticking {
            return;
        }
        self.ticking = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let more = this.update(cx, |s, cx| {
                    cx.notify();
                    s.ticking = !engine().jobs.lock().unwrap().is_empty();
                    s.ticking
                });
                if !matches!(more, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn finished(&mut self, j: Arc<Job>, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking.as_ref().is_some_and(|a| a.id == j.id) {
            self.asking = None
        }
        self.look_for_question(window, cx);
        let mine = self.mine.remove(&j.id);
        // disks that don't tell about changes
        let ids: Vec<u64> = self.tabs[self.tab]
            .panes
            .iter()
            .filter(|p| !matches!(p.at, Place::Search { .. }))
            .map(|p| p.id)
            .collect();
        for i in ids {
            self.load(i, true, cx)
        }
        self.look_around(false, cx);
        if !mine {
            return;
        }
        let bad = j.errors.lock().unwrap().clone();
        let steps = engine()
            .undo
            .lock()
            .unwrap()
            .last()
            .filter(|p| p.title == j.title)
            .map(|p| p.steps.clone())
            .unwrap_or_default();
        if let Some(d) = self.pane().here() {
            let new: Vec<PathBuf> = steps
                .iter()
                .filter_map(|s| match s {
                    Step::Made(p) | Step::Moved { now: p, .. } => Some(p.clone()),
                    _ => None,
                })
                .filter(|p| p.parent() == Some(&d))
                .collect();
            if !new.is_empty() && self.rename.is_none() {
                self.pane_mut().want = Some(new)
            }
        }
        if j.needs_password.load(Relaxed) {
            self.ask_archive_password(&j, window, cx);
            return;
        }
        if !bad.is_empty() {
            let t = if bad.len() == 1 {
                bad[0].clone()
            } else {
                format!("{}; and {} more", bad[0], bad.len() - 1)
            };
            self.say(t, "alert-triangle", true, None, cx);
            return;
        }
        if j.state() != State::Done {
            return;
        }
        let took = j.started.elapsed() > Duration::from_secs(6);
        if took && !window.is_window_active() {
            apps::start(
                &[
                    "notify-send".into(),
                    "-a".into(),
                    "Burrow".into(),
                    "-i".into(),
                    "folder".into(),
                    "done".into(),
                    j.title.clone(),
                ],
                None,
            )
            .ok();
        }
        let undo = !matches!(j.task, Work::Delete { .. } | Work::EmptyTrash)
            && !j.title.starts_with("undo");
        if let Some(t) = j.title.strip_prefix("undo: ") {
            self.say(
                format!("undone: {t}"),
                "arrow-back-up",
                false,
                Some((
                    "redo".to_string(),
                    Rc::new(|s: &mut Files, w: &mut Window, cx: &mut Context<Files>| {
                        s.run(Cmd::Redo, w, cx)
                    }) as Act,
                )),
                cx,
            );
            return;
        }
        if j.quiet && !matches!(&j.task, Work::Rename { pairs } if pairs.len() > 1) {
            return;
        }
        let done = match &j.task {
            Work::Trash { src } => format!(
                "{} in the trash",
                if src.len() == 1 {
                    format!(
                        "“{}”",
                        src[0].file_name().unwrap_or_default().to_string_lossy()
                    )
                } else {
                    model::plural(src.len(), "item")
                }
            ),
            _ => j.title.clone(),
        };
        self.say(
            done,
            j.icon,
            false,
            undo.then(|| {
                (
                    "undo".to_string(),
                    Rc::new(|s: &mut Files, w: &mut Window, cx: &mut Context<Files>| {
                        s.run(Cmd::Undo, w, cx)
                    }) as Act,
                )
            }),
            cx,
        );
    }

    pub fn say(
        &mut self,
        text: impl Into<String>,
        icon: &'static str,
        bad: bool,
        act: Option<(String, Act)>,
        cx: &mut Context<Self>,
    ) {
        let id = self.id();
        self.toasts.push(Toast {
            id,
            text: text.into(),
            icon,
            bad,
            act,
            gone: false,
        });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(if bad { 9 } else { 5 }))
                .await;
            this.update(cx, |s, cx| s.hush(id, cx)).ok();
        })
        .detach();
    }

    /// a word goes away, not at once
    pub fn hush(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(t) = self.toasts.iter_mut().find(|t| t.id == id) {
            t.gone = true
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(260))
                .await;
            this.update(cx, |s, cx| {
                s.toasts.retain(|t| t.id != id);
                cx.notify()
            })
            .ok();
        })
        .detach();
    }

    /// another tab comes from its side
    #[allow(clippy::wrong_self_convention)]
    pub fn to_tab(&mut self, i: usize, cx: &mut Context<Self>) {
        if i >= self.tabs.len() || i == self.tab {
            return;
        }
        let way = if i > self.tab { 1. } else { -1. };
        self.tab = i;
        for p in &mut self.tabs[i].panes {
            p.way = way;
            p.landed = Instant::now()
        }
        self.chosen(cx);
    }

    fn names(v: &[Item]) -> String {
        if let [e] = v {
            format!("“{}”", e.name)
        } else {
            model::plural(v.len(), "item")
        }
    }

    fn copy(&mut self, cut: bool, cx: &mut Context<Self>) {
        let v = self.pane().picked();
        if v.is_empty() {
            return;
        }
        if let Place::Archive { .. } = self.pane().at {
            self.say(
                "extract it first: files inside of an archive have no place of their own",
                "archive",
                false,
                None,
                cx,
            );
            return;
        }
        let p: Vec<PathBuf> = v.iter().map(|e| e.path.clone()).collect();
        self.cutting = if cut {
            p.iter().cloned().collect()
        } else {
            HashSet::new()
        };
        match clip::put(&p, cut) {
            Ok(()) => self.say(
                format!("{} {}", if cut { "cut" } else { "copied" }, Self::names(&v)),
                if cut { "cut" } else { "copy" },
                false,
                None,
                cx,
            ),
            Err(e) => self.say(
                format!("the clipboard did not take it: {e}"),
                "alert-triangle",
                true,
                None,
                cx,
            ),
        }
    }

    fn paste(&mut self, link: bool, cx: &mut Context<Self>) {
        let Some(d) = self.pane().here() else { return };
        cx.spawn(async move |this, cx| {
            let h = off(clip::read).await;
            this.update(cx, |s, cx| match h {
                Held::Files(v, _) if link => {
                    s.work(Work::Link { src: v, to: d }, cx);
                }
                Held::Files(v, true) => {
                    s.cutting.clear();
                    clip::clear();
                    s.work(Work::Move { src: v, to: d }, cx);
                }
                Held::Files(v, false) => {
                    s.work(Work::Copy { src: v, to: d }, cx);
                }
                Held::Image(ext, b) => {
                    let p = ops::free(&d.join(format!(
                        "picture {}.{ext}",
                        jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H-%M-%S")
                    )));
                    s.put_bytes(p, b, cx)
                }
                Held::Text(t) => {
                    let p = ops::free(&d.join("text.txt"));
                    s.put_bytes(p, t.into_bytes(), cx)
                }
                Held::Nothing => s.say("there is nothing to paste", "clipboard", false, None, cx),
            })
            .ok();
        })
        .detach();
    }

    fn put_bytes(&mut self, p: PathBuf, b: Vec<u8>, cx: &mut Context<Self>) {
        let t = archive::shelf().join(format!("paste-{}", std::process::id()));
        if let Err(e) = std::fs::write(&t, b) {
            self.say(e.to_string(), "alert-triangle", true, None, cx);
            return;
        }
        self.work(
            Work::File {
                path: p,
                from: Some(t),
            },
            cx,
        );
    }

    /// files that were let go over a folder
    pub fn dropped(
        &mut self,
        v: Vec<PathBuf>,
        to: PathBuf,
        m: Modifiers,
        own: bool,
        cx: &mut Context<Self>,
    ) {
        let v: Vec<PathBuf> = v
            .into_iter()
            .filter(|p| p != &to && (p.parent() != Some(&to) || m.control))
            .collect();
        if v.is_empty() {
            return;
        }
        if to == ops::home_trash() {
            self.work(Work::Trash { src: v }, cx);
            return;
        }
        use std::os::unix::fs::MetadataExt;
        let dev = |p: &Path| std::fs::symlink_metadata(p).map(|m| m.dev()).unwrap_or(0);
        let near = v.iter().all(|p| dev(p) == dev(&to));
        let t = if m.alt || m.control && m.shift {
            Work::Link { src: v, to }
        } else if m.control || !m.shift && (!own || !near) {
            Work::Copy { src: v, to }
        } else {
            Work::Move { src: v, to }
        };
        self.work(t, cx);
    }

    pub fn begin_rename(&mut self, e: Item, window: &mut Window, cx: &mut Context<Self>) {
        let i = cx.new(|cx| {
            let mut i = Input::new(&e.name, "name", window, cx);
            let n = if e.dir {
                e.name.len()
            } else {
                model::split_name(&e.name).0.len()
            };
            i.select(0..n, cx);
            i
        });
        let sub = cx.subscribe_in(&i, window, |s, i, ev, w, cx| match ev {
            InputEvent::Submit | InputEvent::Blur | InputEvent::Tab(_) => {
                let t = i.read(cx).text().trim().to_string();
                let Some((p, ..)) = s.rename.take() else {
                    return;
                };
                if !matches!(ev, InputEvent::Blur) {
                    w.focus(&s.focus, cx)
                }
                s.rename_to(&p, &t, cx);
                if let InputEvent::Tab(back) = ev {
                    s.step(if *back { -1 } else { 1 }, false, cx);
                    let c = s.pane().cursor.and_then(|c| s.pane().order.get(c).cloned());
                    if let Some(e) = c {
                        s.begin_rename(e, w, cx)
                    }
                }
                cx.notify();
            }
            InputEvent::Cancel => {
                s.rename = None;
                w.focus(&s.focus, cx);
                cx.notify()
            }
            _ => {}
        });
        window.focus(&i.read(cx).focus.clone(), cx);
        self.rename = Some((e.path.clone(), i, sub));
        cx.notify();
    }

    fn rename_to(&mut self, p: &Path, name: &str, cx: &mut Context<Self>) {
        if name.is_empty() || p.file_name().is_some_and(|n| n.to_string_lossy() == name) {
            return;
        }
        if name.contains('/') || name == "." || name == ".." {
            self.say(
                "a name can't have / in it",
                "alert-triangle",
                true,
                None,
                cx,
            );
            return;
        }
        let to = p.with_file_name(name);
        self.work(
            Work::Rename {
                pairs: vec![(p.into(), to)],
            },
            cx,
        );
    }

    fn make(
        &mut self,
        folder: bool,
        from: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(d) = self.pane().here() else { return };
        let base = match &from {
            Some(t) => t
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            None if folder => "new folder".into(),
            None => "new file.txt".into(),
        };
        let p = ops::free(&d.join(base));
        let j = self.work(
            if folder {
                Work::Folder { path: p.clone() }
            } else {
                Work::File {
                    path: p.clone(),
                    from,
                }
            },
            cx,
        );
        let id = self.pane().id;
        cx.spawn_in(window, async move |this, cx| {
            // named right after it is there
            for _ in 0..60 {
                cx.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
                if j.state() == State::Failed {
                    return;
                }
                let done = this.update_in(cx, |s, w, cx| {
                    let Some(pane) = s.find(id) else { return true };
                    let Some(ix) = pane.order.iter().position(|e| e.path == p) else {
                        return false;
                    };
                    let e = pane.order[ix].clone();
                    if s.pane().id == id {
                        s.select_only(ix, cx);
                        s.begin_rename(e, w, cx)
                    }
                    true
                });
                if done.unwrap_or(true) {
                    return;
                }
            }
        })
        .detach();
    }

    fn gather(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(d), v) = (self.pane().here(), self.pane().picked()) else {
            return;
        };
        if v.is_empty() {
            return;
        }
        let to = ops::free(&d.join("new folder"));
        let j = self.work(Work::Folder { path: to.clone() }, cx);
        let src = v.iter().map(|e| e.path.clone()).collect();
        let id = self.pane().id;
        cx.spawn_in(window, async move |this, cx| {
            while matches!(j.state(), State::Waiting | State::Running) {
                cx.background_executor()
                    .timer(Duration::from_millis(10))
                    .await
            }
            if j.state() != State::Done {
                return;
            }
            let j = this.update(cx, |s, cx| {
                s.work(
                    Work::Move {
                        src,
                        to: to.clone(),
                    },
                    cx,
                )
            });
            let Ok(j) = j else { return };
            while matches!(j.state(), State::Waiting | State::Running) {
                cx.background_executor()
                    .timer(Duration::from_millis(20))
                    .await
            }
            for _ in 0..50 {
                cx.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
                let done = this.update_in(cx, |s, w, cx| {
                    let Some(p) = s.find(id) else { return true };
                    let Some(ix) = p.order.iter().position(|e| e.path == to) else {
                        return false;
                    };
                    let e = p.order[ix].clone();
                    s.select_only(ix, cx);
                    s.begin_rename(e, w, cx);
                    true
                });
                if done.unwrap_or(true) {
                    return;
                }
            }
        })
        .detach();
    }

    fn remove(&mut self, good: bool, window: &mut Window, cx: &mut Context<Self>) {
        let v = self.pane().picked();
        if v.is_empty() || matches!(self.pane().at, Place::Archive { .. }) {
            return;
        }
        let good = good || matches!(self.pane().at, Place::Trash);
        let src: Vec<PathBuf> = v.iter().map(|e| e.path.clone()).collect();
        let n = Self::names(&v);
        // the next one is chosen, so that the key can be pressed again
        let next = {
            let p = self.pane();
            let i = p
                .order
                .iter()
                .position(|e| p.sel.contains(&e.path))
                .unwrap_or(0);
            p.order[i..]
                .iter()
                .find(|e| !p.sel.contains(&e.path))
                .or_else(|| p.order[..i].last())
                .map(|e| e.path.clone())
        };
        let act: Act = Rc::new(move |s, _, cx| {
            if let Some(n) = &next {
                s.pane_mut().want = Some(vec![n.clone()])
            }
            let src = src.clone();
            s.work(
                if good {
                    Work::Delete { src }
                } else {
                    Work::Trash { src }
                },
                cx,
            );
        });
        let ask = if good {
            conf(cx).ask_delete
        } else {
            conf(cx).ask_trash
        };
        if ask {
            let d = if good {
                Dialog::ask(
                    &format!("delete {n} for good?"),
                    "It does not go to the trash and can't be brought back.",
                    "delete",
                    true,
                    act,
                )
            } else {
                Dialog::ask(
                    &format!("move {n} to the trash?"),
                    "It can be put back from there.",
                    "to the trash",
                    false,
                    act,
                )
            };
            self.dialog(d, window, cx);
        } else {
            act(self, window, cx)
        }
    }

    pub fn tag(&mut self, name: &str, cx: &mut Context<Self>) {
        let v = self.pane().picked();
        if v.is_empty() {
            return;
        }
        let on = !v.iter().all(|e| e.tags.iter().any(|t| t == name));
        let mut bad = None;
        let mut done = vec![];
        for e in &v {
            let mut t = e.tags.clone();
            t.retain(|x| x != name);
            if on {
                t.push(name.into())
            }
            match model::write_tags(&e.path, &t) {
                Ok(()) => done.push(e.path.clone()),
                Err(_) => bad = Some(e.name.clone()),
            }
        }
        set_mem(cx, |m| {
            let s = m.tagged.entry(name.into()).or_default();
            for p in done {
                if on {
                    s.insert(p);
                } else {
                    s.remove(&p);
                }
            }
        });
        if let Some(n) = bad {
            self.say(
                format!("this disk can't keep tags: {n}"),
                "alert-triangle",
                true,
                None,
                cx,
            )
        }
        let id = self.pane().id;
        self.load(id, true, cx);
    }

    pub fn star(&mut self, d: PathBuf, cx: &mut Context<Self>) {
        let had = conf(cx).places.contains(&d);
        set_conf(cx, |c| {
            if had {
                c.places.retain(|p| *p != d)
            } else {
                c.places.push(d.clone())
            }
        });
        self.say(
            if had {
                "taken out of the places"
            } else {
                "kept in the places"
            },
            "star",
            false,
            None,
            cx,
        );
    }

    pub fn terminal(&mut self, d: PathBuf, cx: &mut Context<Self>) {
        let t = apps::terminal(&conf(cx).terminal);
        let base = t.rsplit('/').next().unwrap_or("").to_string();
        let mut a = vec![t];
        match base.as_str() {
            "ghostty" | "foot" | "alacritty" | "gnome-terminal" => {
                a.push(format!("--working-directory={}", d.display()))
            }
            "kitty" => a.extend(["-d".into(), d.display().to_string()]),
            "konsole" => a.extend(["--workdir".into(), d.display().to_string()]),
            "wezterm" => a.extend(["start".into(), "--cwd".into(), d.display().to_string()]),
            _ => {}
        }
        if let Err(e) = apps::start(&a, Some(&d)) {
            self.say(
                format!("the terminal did not start: {e}"),
                "alert-triangle",
                true,
                None,
                cx,
            )
        }
    }

    fn share(&mut self, cx: &mut Context<Self>) {
        let v: Vec<String> = self
            .pane()
            .picked()
            .iter()
            .filter(|e| !e.dir)
            .map(|e| e.path.display().to_string())
            .collect();
        if v.is_empty() {
            self.say(
                "choose files: folders have to be compressed first",
                "share",
                false,
                None,
                cx,
            );
            return;
        }
        self.say("sending to xvii…", "cloud-upload", false, None, cx);
        cx.spawn(async move |this, cx| {
            let r = off(move || {
                std::process::Command::new("shell-xvii")
                    .arg("share")
                    .args(&v)
                    .output()
            })
            .await;
            this.update(cx, |s, cx| match r {
                Ok(o) if o.status.success() => {
                    let t = String::from_utf8_lossy(&o.stdout).into_owned();
                    match t
                        .split(['"', ' ', '\n'])
                        .find(|w| w.starts_with("https://"))
                    {
                        Some(u) => {
                            clip::text(u);
                            s.say(
                                format!("the link is in the clipboard: {u}"),
                                "link",
                                false,
                                None,
                                cx,
                            )
                        }
                        None => s.say(
                            "sent, but no link came back",
                            "alert-triangle",
                            true,
                            None,
                            cx,
                        ),
                    }
                }
                Ok(o) => {
                    let e = String::from_utf8_lossy(&o.stderr);
                    s.say(
                        format!("xvii: {}", e.lines().last().unwrap_or("it did not work")),
                        "alert-triangle",
                        true,
                        None,
                        cx,
                    )
                }
                Err(_) => s.say("shell-xvii is not here", "alert-triangle", true, None, cx),
            })
            .ok();
        })
        .detach();
    }

    pub fn send(&mut self, what: &'static str, to: String, name: String, cx: &mut Context<Self>) {
        let v: Vec<PathBuf> = self
            .pane()
            .picked()
            .iter()
            .filter(|e| !e.dir)
            .map(|e| e.path.clone())
            .collect();
        if v.is_empty() {
            self.say(
                "choose files, folders can't go this way",
                "send",
                false,
                None,
                cx,
            );
            return;
        }
        self.say(format!("sending to {name}…"), "send", false, None, cx);
        cx.spawn(async move |this, cx| {
            let r = off(move || {
                if what == "phone" {
                    places::to_phone(&v, &to)
                } else {
                    places::taildrop(&v, &to)
                }
            })
            .await;
            this.update(cx, |s, cx| match r {
                Ok(()) => s.say(format!("{name} has it"), "check", false, None, cx),
                Err(e) => s.say(format!("{name}: {e}"), "alert-triangle", true, None, cx),
            })
            .ok();
        })
        .detach();
    }

    // ─── looks ───

    pub fn look(&mut self, f: impl FnOnce(&mut Look), cx: &mut Context<Self>) {
        let p = self.pane_mut();
        let old = p.look.view;
        f(&mut p.look);
        let (l, at, id, changed) = (p.look.clone(), p.at.clone(), p.id, p.look.view != old);
        if self.picker.is_none() {
            let own = conf(cx).remember_folders;
            set_conf(cx, |c| match at.dir() {
                Some(d) if own => {
                    if l == c.look {
                        c.folders.remove(d);
                    } else {
                        c.folders.insert(d.into(), l);
                    }
                }
                _ => c.look = l,
            });
        }
        if changed {
            let p = self.pane_mut();
            p.shown_at = Instant::now();
            p.landed = Instant::now();
            p.way = 0.;
            self.load(id, true, cx)
        }
        self.arrange_one(id, cx);
        if let Some(c) = self.pane().cursor {
            self.pane().reveal(c)
        }
        self.chosen(cx);
    }

    pub fn zoom(&mut self, by: f32, cx: &mut Context<Self>) {
        self.look(|l| l.zoom = (l.zoom + by).clamp(32., 256.), cx)
    }

    pub fn toggle_branch(&mut self, d: PathBuf, cx: &mut Context<Self>) {
        let id = self.pane().id;
        let p = self.pane_mut();
        if !p.open.remove(&d) {
            p.open.insert(d);
            self.load(id, true, cx);
        } else {
            p.open.retain(|o| !o.starts_with(&d));
            self.arrange_one(id, cx);
        }
    }

    // ─── fields ───

    pub fn edit_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = match &self.pane().at {
            Place::Dir(d) => {
                let mut t = model::tilde(d);
                if !t.ends_with('/') {
                    t.push('/')
                }
                t
            }
            _ => String::new(),
        };
        let i = cx.new(|cx| {
            let mut i = Input::new(&t, "a path, or an address like smb://…", window, cx);
            i.select(0..t.len(), cx);
            i
        });
        let sub = cx.subscribe_in(&i, window, |s, i, ev, w, cx| {
            let t = i.read(cx).text().to_string();
            match ev {
                InputEvent::Changed => {
                    let v = complete(&t);
                    if let Some(e) = &mut s.path_edit {
                        e.1 = v;
                        e.2 = 0
                    }
                    cx.notify()
                }
                InputEvent::Tab(_) => {
                    if let Some(e) = &s.path_edit
                        && let Some(p) = e.1.get(e.2)
                    {
                        let t = format!("{}/", model::tilde(p));
                        i.update(cx, |i, cx| {
                            i.set(&t, cx);
                            cx.emit(InputEvent::Changed)
                        })
                    }
                }
                InputEvent::Up | InputEvent::Down => {
                    if let Some(e) = &mut s.path_edit
                        && !e.1.is_empty()
                    {
                        let n = e.1.len();
                        e.2 = if *ev == InputEvent::Down {
                            (e.2 + 1) % n
                        } else {
                            (e.2 + n - 1) % n
                        };
                        cx.notify()
                    }
                }
                InputEvent::Submit => {
                    if t.contains("://") && !t.starts_with("file://") {
                        s.path_edit = None;
                        w.focus(&s.focus, cx);
                        s.connect(t, String::new(), String::new(), false, w, cx);
                        return;
                    }
                    if let Some(to) = match t.trim().trim_end_matches('/') {
                        "trash" | "trash:" => Some(Place::Trash),
                        "recent" | "recent:" => Some(Place::Recent),
                        _ => None,
                    } {
                        s.path_edit = None;
                        w.focus(&s.focus, cx);
                        s.go(to, cx);
                        return;
                    }
                    let mut p = model::expand(&t);
                    if !p.exists()
                        && let Some(e) = &s.path_edit
                        && let Some(c) = e.1.get(e.2)
                    {
                        p = c.clone()
                    }
                    if !p.is_absolute()
                        && let Some(h) = s.pane().here()
                    {
                        p = h.join(p)
                    }
                    if p.is_dir() {
                        s.path_edit = None;
                        w.focus(&s.focus, cx);
                        s.go(Place::Dir(std::path::absolute(&p).unwrap_or(p)), cx)
                    } else if p.exists() {
                        s.path_edit = None;
                        w.focus(&s.focus, cx);
                        s.show(vec![p], cx)
                    } else {
                        s.say("there is no such place", "alert-triangle", true, None, cx)
                    }
                }
                InputEvent::Cancel => {
                    s.path_edit = None;
                    w.focus(&s.focus, cx);
                    cx.notify()
                }
                InputEvent::Blur => {
                    s.path_edit = None;
                    cx.notify()
                }
            }
        });
        window.focus(&i.read(cx).focus.clone(), cx);
        self.path_edit = Some((i, vec![], 0, sub));
        cx.notify();
    }

    /// goes to the folder of files and chooses them
    pub fn show(&mut self, v: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(d) = v.first().and_then(|p| p.parent()).map(Path::to_path_buf) else {
            return;
        };
        let same = self.pane().at == Place::Dir(d.clone());
        if v.iter().any(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'))
        }) && !conf(cx).hidden
        {
            set_conf(cx, |c| c.hidden = true)
        }
        if !same {
            self.go(Place::Dir(d), cx)
        }
        self.pane_mut().want = Some(v);
        if same {
            let id = self.pane().id;
            self.arrived(id, cx)
        }
    }

    pub fn begin_filter(&mut self, first: &str, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.pane().id;
        let i = cx.new(|cx| Input::new(first, "filter this folder", window, cx));
        let sub = cx.subscribe_in(&i, window, move |s, i, ev, w, cx| match ev {
            InputEvent::Changed => {
                let t = i.read(cx).text().to_string();
                if let Some(p) = s.find(id) {
                    p.filter = t;
                    p.cursor = None
                }
                s.arrange_one(id, cx)
            }
            InputEvent::Submit | InputEvent::Down => {
                w.focus(&s.focus, cx);
                if s.pane().cursor.is_none() && !s.pane().order.is_empty() {
                    s.select_only(0, cx)
                }
                if *ev == InputEvent::Submit && s.pane().order.len() == 1 {
                    s.run(Cmd::Open, w, cx)
                }
            }
            InputEvent::Cancel => {
                s.filter = None;
                if let Some(p) = s.find(id) {
                    p.filter.clear()
                }
                s.arrange_one(id, cx);
                w.focus(&s.focus, cx)
            }
            _ => {}
        });
        window.focus(&i.read(cx).focus.clone(), cx);
        self.filter = Some((id, i, sub));
        cx.notify();
    }

    pub fn begin_search(&mut self, inside: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((i, was, _)) = &mut self.search {
            *was = inside;
            let f = i.read(cx).focus.clone();
            window.focus(&f, cx);
            self.search_now(cx);
            return;
        }
        let i = cx.new(|cx| Input::new("", "search here and below", window, cx));
        let sub = cx.subscribe_in(&i, window, |s, i, ev, w, cx| match ev {
            InputEvent::Changed => {
                let t = i.read(cx).text().to_string();
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(220))
                        .await;
                    this.update(cx, |s, cx| {
                        if s.search.as_ref().is_some_and(|x| x.0.read(cx).text() == t) {
                            s.search_now(cx)
                        }
                    })
                    .ok();
                })
                .detach();
            }
            InputEvent::Submit | InputEvent::Down => {
                s.search_now(cx);
                w.focus(&s.focus, cx);
                if s.pane().cursor.is_none() && !s.pane().order.is_empty() {
                    s.select_only(0, cx)
                }
            }
            InputEvent::Cancel => {
                s.end_search(cx);
                w.focus(&s.focus, cx)
            }
            _ => {}
        });
        window.focus(&i.read(cx).focus.clone(), cx);
        self.search = Some((i, inside, sub));
        cx.notify();
    }

    pub fn end_search(&mut self, cx: &mut Context<Self>) {
        self.search = None;
        self.leave_search(cx);
        cx.notify();
    }

    /// to where the search began; what was found does not stay on the way back
    fn leave_search(&mut self, cx: &mut Context<Self>) {
        let Place::Search { root, .. } = self.pane().at.clone() else {
            return;
        };
        if self.pane().back.is_empty() {
            self.go(Place::Dir(root), cx);
            self.pane_mut().back.clear();
            return;
        }
        self.history(false, cx);
        self.pane_mut().ahead.pop();
    }

    pub fn search_now(&mut self, cx: &mut Context<Self>) {
        let Some((i, inside, _)) = &self.search else {
            return;
        };
        let (text, inside) = (i.read(cx).text().trim().to_string(), *inside);
        let root = match &self.pane().at {
            Place::Dir(d) => d.clone(),
            Place::Search { root, .. } => root.clone(),
            _ => home(),
        };
        let keep = self.search.take();
        if text.is_empty() {
            self.leave_search(cx)
        } else {
            let to = Place::Search { root, text, inside };
            if self.pane().at != to {
                self.go(to, cx)
            }
        }
        self.search = keep;
        cx.notify();
    }

    // ─── menus ───

    pub fn show_menu(
        &mut self,
        at: Point<Pixels>,
        items: Vec<MenuItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.id();
        window.focus(&self.focus, cx);
        self.menu = Some(Menu {
            at,
            items,
            cursor: None,
            open: None,
            inner: None,
            id,
        });
        cx.notify();
    }

    pub fn item(c: Cmd) -> MenuItem {
        let d = cmd::def(c);
        MenuItem::Do {
            title: d.title.into(),
            icon: d.icon,
            img: None,
            keys: d.keys.first().map(|k| cmd::nice(k)).unwrap_or_default(),
            danger: matches!(c, Cmd::Delete | Cmd::EmptyTrash),
            on: None,
            dot: None,
            act: Rc::new(move |s, w, cx| s.run(c, w, cx)),
        }
    }

    pub fn act(
        title: impl Into<SharedString>,
        icon: &'static str,
        f: impl Fn(&mut Files, &mut Window, &mut Context<Files>) + 'static,
    ) -> MenuItem {
        MenuItem::Do {
            title: title.into(),
            icon,
            img: None,
            keys: String::new(),
            danger: false,
            on: None,
            dot: None,
            act: Rc::new(f),
        }
    }

    pub fn check(
        title: &'static str,
        icon: &'static str,
        on: bool,
        f: impl Fn(&mut Files, &mut Window, &mut Context<Files>) + 'static,
    ) -> MenuItem {
        MenuItem::Do {
            title: title.into(),
            icon,
            img: None,
            keys: String::new(),
            danger: false,
            on: Some(on),
            dot: None,
            act: Rc::new(f),
        }
    }

    pub fn file_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let v = self.pane().picked();
        if v.is_empty() {
            return self.space_menu(at, window, cx);
        }
        let one = v.len() == 1;
        let e = v[0].clone();
        let mut m = vec![];
        match &self.pane().at {
            Place::Trash => {
                m = vec![
                    Self::item(Cmd::Restore),
                    Self::item(Cmd::QuickLook),
                    MenuItem::Line,
                    Self::item(Cmd::Properties),
                    MenuItem::Line,
                    Self::item(Cmd::Delete),
                ];
                return self.show_menu(at, m, window, cx);
            }
            Place::Archive { .. } => {
                m = vec![
                    Self::item(Cmd::Open),
                    Self::act("extract here", "package", |s, _, cx| s.pull(None, cx)),
                    Self::item(Cmd::ExtractTo),
                ];
                return self.show_menu(at, m, window, cx);
            }
            _ => {}
        }
        m.push(Self::item(Cmd::Open));
        if one && e.dir {
            m.push(Self::item(Cmd::OpenTab));
            m.push(Self::item(Cmd::OpenSide))
        }
        if self.picker.is_some() {
            m.extend([
                Self::item(Cmd::QuickLook),
                MenuItem::Line,
                Self::item(Cmd::Rename),
                Self::item(Cmd::Trash),
                Self::item(Cmd::Properties),
            ]);
            return self.show_menu(at, m, window, cx);
        }
        if v.iter().all(|e| !e.dir) {
            let paths: Vec<PathBuf> = v.iter().map(|e| e.path.clone()).collect();
            let mut a: Vec<MenuItem> = apps::for_mime(&apps::mime_of(&e.path))
                .into_iter()
                .take(9)
                .map(|a| {
                    let (p, icon, name) = (paths.clone(), a.icon.clone(), a.name.clone());
                    MenuItem::Do {
                        title: name.into(),
                        icon: "app-window",
                        img: icon,
                        keys: String::new(),
                        danger: false,
                        on: None,
                        dot: None,
                        act: Rc::new(move |s, _, cx| s.launch_with(a.clone(), p.clone(), cx)),
                    }
                })
                .collect();
            a.push(MenuItem::Line);
            a.push(Self::act("another program…", "apps", |s, w, cx| {
                s.run(Cmd::OpenWith, w, cx)
            }));
            m.push(MenuItem::More {
                title: "open with".into(),
                icon: "apps",
                items: a,
            });
        }
        m.push(Self::item(Cmd::QuickLook));
        if matches!(
            self.pane().at,
            Place::Search { .. } | Place::Recent | Place::Tag(_)
        ) {
            let p = e.path.clone();
            m.push(Self::act(
                "show in its folder",
                "folder-open",
                move |s, _, cx| s.show(vec![p.clone()], cx),
            ))
        }
        m.extend([MenuItem::Line, Self::item(Cmd::Cut), Self::item(Cmd::Copy)]);
        if one && e.dir {
            let d = e.path.clone();
            m.push(Self::act("paste into it", "clipboard", move |s, _, cx| {
                let id = s.pane().id;
                let old = s.pane().at.clone();
                s.pane_mut().at = Place::Dir(d.clone());
                s.paste(false, cx);
                if let Some(p) = s.find(id) {
                    p.at = old
                }
            }))
        }
        m.extend([Self::item(Cmd::Duplicate), Self::item(Cmd::CopyPath)]);
        if self.other().is_some() {
            m.extend([Self::item(Cmd::CopyAcross), Self::item(Cmd::MoveAcross)])
        }
        m.push(MenuItem::Line);
        m.push(Self::item(Cmd::Rename));
        if v.iter().all(|e| {
            !e.dir
                && archive::opens(&e.path)
                && matches!(e.kind, Kind::Archive | Kind::Package | Kind::Disk)
        }) {
            m.extend([Self::item(Cmd::Extract), Self::item(Cmd::ExtractTo)])
        }
        m.push(Self::item(Cmd::Compress));
        if v.len() > 1 {
            m.push(Self::item(Cmd::Gather))
        }
        let tags: Vec<MenuItem> = conf(cx)
            .tags
            .clone()
            .into_iter()
            .map(|(n, h)| {
                let on = v.iter().all(|e| e.tags.contains(&n));
                let k = n.clone();
                MenuItem::Do {
                    title: n.into(),
                    icon: "tag",
                    img: None,
                    keys: String::new(),
                    danger: false,
                    on: Some(on),
                    dot: Some(h),
                    act: Rc::new(move |s, _, cx| s.tag(&k, cx)),
                }
            })
            .collect();
        m.push(MenuItem::More {
            title: "tags".into(),
            icon: "tags",
            items: tags,
        });
        let mut send: Vec<MenuItem> = self
            .side
            .phones
            .iter()
            .map(|p| {
                let p = p.clone();
                Self::act(p.name.clone(), "device-mobile", move |s, _, cx| {
                    s.send("phone", p.id.clone(), p.name.clone(), cx)
                })
            })
            .collect();
        send.extend(self.side.peers.iter().filter(|p| p.online).map(|p| {
            let p = p.clone();
            Self::act(p.name.clone(), "device-laptop", move |s, _, cx| {
                s.send("tail", p.ip.clone(), p.name.clone(), cx)
            })
        }));
        if apps::which("shell-xvii").is_some() {
            send.push(Self::item(Cmd::ShareLink))
        }
        if !send.is_empty() {
            m.push(MenuItem::More {
                title: "send".into(),
                icon: "send",
                items: send,
            })
        }
        if one && e.kind == Kind::Image && coral::desktop::wallpaper() {
            m.push(Self::item(Cmd::Wallpaper))
        }
        if v.iter().all(|e| e.dir) {
            m.push(Self::colour_menu(
                v.iter().map(|e| e.path.clone()).collect(),
                cx,
            ))
        }
        if one && e.dir {
            let d = e.path.clone();
            m.push(Self::item(Cmd::Star));
            m.push(Self::act(
                "terminal in it",
                "terminal-2",
                move |s, _, cx| s.terminal(d.clone(), cx),
            ))
        }
        m.extend([
            MenuItem::Line,
            Self::item(Cmd::Trash),
            MenuItem::Line,
            Self::item(Cmd::Properties),
        ]);
        self.show_menu(at, m, window, cx);
    }

    /// a colour of its own for a folder
    pub fn colour_menu(v: Vec<PathBuf>, cx: &App) -> MenuItem {
        let now = v.first().and_then(|p| conf(cx).tints.get(p).copied());
        let give = |h: Option<f32>| -> Act {
            let v = v.clone();
            Rc::new(move |_, _, cx| {
                set_conf(cx, |c| {
                    for p in &v {
                        match h {
                            Some(h) => {
                                c.tints.insert(p.clone(), h);
                            }
                            None => {
                                c.tints.remove(p);
                            }
                        }
                    }
                })
            })
        };
        let mut items = vec![
            MenuItem::Do {
                title: "as all the others".into(),
                icon: "folder",
                img: None,
                keys: String::new(),
                danger: false,
                on: Some(now.is_none()),
                dot: None,
                act: give(None),
            },
            MenuItem::Line,
        ];
        items.extend(settings::HUES.iter().map(|(n, h)| MenuItem::Do {
            title: (*n).into(),
            icon: "folder",
            img: None,
            keys: String::new(),
            danger: false,
            on: Some(now == Some(*h)),
            dot: Some(*h),
            act: give(Some(*h)),
        }));
        MenuItem::More {
            title: "colour".into(),
            icon: "palette",
            items,
        }
    }

    pub fn space_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let mut m = vec![];
        match &self.pane().at {
            Place::Trash => m.extend([Self::item(Cmd::EmptyTrash), MenuItem::Line]),
            Place::Dir(_) => {
                let mut n = vec![Self::act("empty file", "file-plus", |s, w, cx| {
                    s.run(Cmd::NewFile, w, cx)
                })];
                if let Some(t) = settings::user_dir("TEMPLATES").filter(|t| *t != home()) {
                    let mut v: Vec<PathBuf> = std::fs::read_dir(t)
                        .into_iter()
                        .flatten()
                        .flatten()
                        .map(|e| e.path())
                        .filter(|p| p.is_file())
                        .collect();
                    v.sort();
                    n.extend(v.into_iter().take(12).map(|p| {
                        Self::act(
                            model::split_name(&p.file_name().unwrap().to_string_lossy())
                                .0
                                .to_string(),
                            "file",
                            move |s, w, cx| s.make(false, Some(p.clone()), w, cx),
                        )
                    }));
                }
                m.push(Self::item(Cmd::NewFolder));
                m.push(if n.len() == 1 {
                    Self::item(Cmd::NewFile)
                } else {
                    MenuItem::More {
                        title: "new file".into(),
                        icon: "file-plus",
                        items: n,
                    }
                });
                m.extend([
                    MenuItem::Line,
                    Self::item(Cmd::Paste),
                    Self::item(Cmd::PasteLink),
                    MenuItem::Line,
                ]);
            }
            _ => {}
        }
        m.push(self.sort_menu());
        m.push(Self::check(
            "hidden files",
            "eye-off",
            conf(cx).hidden,
            |s, w, cx| s.run(Cmd::Hidden, w, cx),
        ));
        m.push(Self::item(Cmd::SelectAll));
        if self.pane().here().is_some() && self.picker.is_none() {
            m.extend([
                MenuItem::Line,
                Self::item(Cmd::Terminal),
                Self::item(Cmd::Properties),
            ])
        }
        self.show_menu(at, m, window, cx);
    }

    pub fn sort_items(&self) -> Vec<MenuItem> {
        let l = self.pane().look.clone();
        let mut m: Vec<MenuItem> = [
            ("name", "sort-ascending-letters", SortBy::Name),
            ("size", "database", SortBy::Size),
            ("changed", "clock", SortBy::Modified),
            ("made", "calendar", SortBy::Created),
            ("type", "file-unknown", SortBy::Type),
        ]
        .into_iter()
        .map(|(t, i, b)| {
            Self::check(t, i, l.sort == b, move |s, _, cx| {
                s.look(
                    |l| {
                        l.desc = if l.sort == b {
                            !l.desc
                        } else {
                            matches!(b, SortBy::Size | SortBy::Modified | SortBy::Created)
                        };
                        l.sort = b
                    },
                    cx,
                )
            })
        })
        .collect();
        m.push(MenuItem::Line);
        m.push(Self::check(
            "the other way round",
            "sort-descending",
            l.desc,
            |s, w, cx| s.run(Cmd::SortFlip, w, cx),
        ));
        m.push(MenuItem::Line);
        for (t, i, g) in [
            ("no groups", "list", GroupBy::None),
            ("groups by type", "layout-list", GroupBy::Type),
            ("groups by date", "calendar", GroupBy::Date),
        ] {
            m.push(Self::check(t, i, l.group == g, move |s, _, cx| {
                s.look(
                    |l| {
                        l.group = g;
                        if g != GroupBy::None {
                            l.view = View::List
                        }
                    },
                    cx,
                )
            }));
        }
        m
    }

    pub fn sort_menu(&self) -> MenuItem {
        MenuItem::More {
            title: "order".into(),
            icon: "sort-ascending",
            items: self.sort_items(),
        }
    }

    // ─── commands ───

    pub fn pull(&mut self, to: Option<PathBuf>, cx: &mut Context<Self>) {
        let Place::Archive { file, inner } = self.pane().at.clone() else {
            return;
        };
        let v = self.pane().picked();
        let full = |n: &str| {
            if inner.is_empty() {
                n.to_string()
            } else {
                format!("{inner}/{n}")
            }
        };
        let members: Vec<String> = v.iter().map(|e| full(&e.name)).collect();
        let to = to
            .or_else(|| file.parent().map(Path::to_path_buf))
            .unwrap_or_else(home);
        let password = self.pane().password.clone();
        if members.is_empty() {
            self.work(
                Work::Extract {
                    src: vec![file],
                    to,
                    password,
                },
                cx,
            );
        } else {
            self.work(
                Work::Pull {
                    archive: file,
                    members,
                    strip: inner,
                    to,
                    password,
                },
                cx,
            );
        }
    }

    pub fn run(&mut self, c: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        if c != Cmd::EditPath {
            self.path_edit = None
        }
        let picked = self.pane().picked();
        let first = picked.first().cloned();
        let paths: Vec<PathBuf> = picked.iter().map(|e| e.path.clone()).collect();
        let real = !matches!(self.pane().at, Place::Archive { .. });
        match c {
            Cmd::Open => {
                if picked.len() > 1
                    && picked.iter().all(|e| !e.dir)
                    && real
                    && self.picker.is_none()
                    && !matches!(self.pane().at, Place::Trash)
                {
                    self.launch(paths, cx)
                } else if picked.len() > 1 && self.picker.is_none() {
                    for e in picked.iter().filter(|e| e.dir) {
                        self.add_tab(Place::Dir(e.path.clone()), cx)
                    }
                } else if picked.len() > 1 {
                    self.pick_accept(window, cx)
                } else if let Some(e) = first {
                    self.open_item(e, window, cx)
                } else if self.picker.is_some() {
                    self.pick_accept(window, cx)
                }
            }
            Cmd::OpenTab if self.picker.is_some() => self.pick_accept(window, cx),
            Cmd::OpenTab => {
                for e in picked.iter().filter(|e| e.dir && real) {
                    self.add_tab(Place::Dir(e.path.clone()), cx)
                }
            }
            Cmd::OpenSide => {
                let at = first
                    .filter(|e| e.dir && real)
                    .map(|e| Place::Dir(e.path.clone()))
                    .unwrap_or_else(|| self.pane().at.clone());
                self.split(Some(at), cx)
            }
            Cmd::OpenWith => {
                if real && !paths.is_empty() {
                    self.open_with(paths, window, cx)
                }
            }
            Cmd::QuickLook => {
                if self.quick.is_some() {
                    self.quick_close(cx)
                } else if let Some(e) = first
                    && real
                {
                    self.quick_show(e, cx)
                }
            }
            Cmd::Properties => {
                let v = if paths.is_empty() {
                    self.pane().here().into_iter().collect()
                } else {
                    paths
                };
                if real && !v.is_empty() {
                    self.properties(v, window, cx)
                }
            }
            Cmd::Rename => match picked.len() {
                0 => {}
                1 if real && !matches!(self.pane().at, Place::Trash) => {
                    self.begin_rename(first.unwrap(), window, cx)
                }
                _ if real => self.bulk(picked, window, cx),
                _ => {}
            },
            Cmd::Cut => self.copy(true, cx),
            Cmd::Copy => self.copy(false, cx),
            Cmd::Paste => self.paste(false, cx),
            Cmd::PasteLink => self.paste(true, cx),
            Cmd::CopyPath => {
                let v = if paths.is_empty() {
                    self.pane().here().into_iter().collect()
                } else {
                    paths
                };
                if !v.is_empty() {
                    clip::text(
                        &v.iter()
                            .map(|p| p.display().to_string())
                            .collect::<Vec<_>>()
                            .join("\n"),
                    );
                    self.say("the path is in the clipboard", "forms", false, None, cx)
                }
            }
            Cmd::Duplicate => {
                if let Some(d) = self.pane().here()
                    && !paths.is_empty()
                {
                    self.work(Work::Copy { src: paths, to: d }, cx);
                }
            }
            Cmd::CopyAcross | Cmd::MoveAcross => {
                if let Some(to) = self.other().and_then(|p| p.here())
                    && real
                    && !paths.is_empty()
                {
                    self.work(
                        if c == Cmd::CopyAcross {
                            Work::Copy { src: paths, to }
                        } else {
                            Work::Move { src: paths, to }
                        },
                        cx,
                    );
                }
            }
            Cmd::Trash => self.remove(false, window, cx),
            Cmd::Delete => self.remove(true, window, cx),
            Cmd::Restore => {
                let items: Vec<_> = picked
                    .iter()
                    .filter_map(|e| e.origin.clone().map(|o| (e.path.clone(), o)))
                    .collect();
                if !items.is_empty() {
                    self.work(Work::Restore { items }, cx);
                }
            }
            Cmd::EmptyTrash => {
                let n = self.side.trash;
                self.dialog(
                    Dialog::ask(
                        "empty the trash?",
                        &format!("{} will be deleted for good.", model::plural(n, "item")),
                        "empty it",
                        true,
                        Rc::new(|s, _, cx| {
                            s.work(Work::EmptyTrash, cx);
                        }),
                    ),
                    window,
                    cx,
                )
            }
            Cmd::NewFolder => self.make(true, None, window, cx),
            Cmd::NewFile => self.make(false, None, window, cx),
            Cmd::Gather => self.gather(window, cx),
            Cmd::Compress => {
                if real && !paths.is_empty() {
                    self.compress(paths, window, cx)
                }
            }
            Cmd::Extract => {
                if !real {
                    self.pull(None, cx)
                } else if let Some(d) = self.pane().here().or_else(|| {
                    paths
                        .first()
                        .and_then(|p| p.parent().map(Path::to_path_buf))
                }) {
                    let v: Vec<PathBuf> = paths.into_iter().filter(|p| archive::opens(p)).collect();
                    if !v.is_empty() {
                        self.work(
                            Work::Extract {
                                src: v,
                                to: d,
                                password: None,
                            },
                            cx,
                        );
                    }
                }
            }
            Cmd::ExtractTo => self.extract_to(window, cx),
            Cmd::SelectAll => {
                if self.picker.as_ref().is_some_and(|p| !p.many()) {
                    return;
                }
                let p = self.pane_mut();
                p.sel = p.order.iter().map(|e| e.path.clone()).collect();
                self.chosen(cx)
            }
            Cmd::Invert => {
                let p = self.pane_mut();
                p.sel = p
                    .order
                    .iter()
                    .filter(|e| !p.sel.contains(&e.path))
                    .map(|e| e.path.clone())
                    .collect();
                self.chosen(cx)
            }
            Cmd::Undo | Cmd::Redo => {
                let r = if c == Cmd::Undo {
                    engine().undo()
                } else {
                    engine().redo()
                };
                // what it says when it is done, or that there was nothing
                if let Some(j) = engine().jobs.lock().unwrap().last() {
                    self.mine.insert(j.id);
                }
                if r.is_none() {
                    self.say(
                        format!(
                            "nothing to {}",
                            if c == Cmd::Undo { "undo" } else { "redo" }
                        ),
                        "history",
                        false,
                        None,
                        cx,
                    )
                }
            }
            Cmd::Star => {
                if let Some(d) = first
                    .filter(|e| e.dir && real)
                    .map(|e| e.path.clone())
                    .or_else(|| self.pane().here())
                {
                    self.star(d, cx)
                }
            }
            Cmd::Wallpaper => {
                if let Some(e) = first.filter(|e| e.kind == Kind::Image && real) {
                    match apps::start(
                        &[
                            "theme".into(),
                            "wallpaper".into(),
                            e.path.display().to_string(),
                        ],
                        None,
                    ) {
                        Ok(()) => self.say(
                            "the wallpaper changes, the colours follow",
                            "wallpaper",
                            false,
                            None,
                            cx,
                        ),
                        Err(x) => self.say(format!("theme: {x}"), "alert-triangle", true, None, cx),
                    }
                }
            }
            Cmd::ShareLink => {
                if real {
                    self.share(cx)
                }
            }
            Cmd::Back => self.history(false, cx),
            Cmd::Forward => self.history(true, cx),
            Cmd::Up => {
                if let Some(p) = self.above() {
                    self.go(p, cx)
                }
            }
            Cmd::Home => self.go(Place::Dir(home()), cx),
            Cmd::Recent => self.go(Place::Recent, cx),
            Cmd::Trashcan => self.go(Place::Trash, cx),
            Cmd::Reload => {
                let id = self.pane().id;
                self.load(id, false, cx);
                self.look_around(true, cx)
            }
            Cmd::EditPath => self.edit_path(window, cx),
            Cmd::Filter => self.begin_filter("", window, cx),
            Cmd::Search => self.begin_search(false, window, cx),
            Cmd::SearchInside => self.begin_search(true, window, cx),
            Cmd::Palette => self.begin_palette(window, cx),
            Cmd::NewTab => {
                let at = self.pane().at.clone();
                self.add_tab(
                    if at.dir().is_some() {
                        at
                    } else {
                        Place::Dir(home())
                    },
                    cx,
                )
            }
            Cmd::CloseTab => {
                let i = self.tab;
                self.close_tab(i, window, cx)
            }
            Cmd::ReopenTab => {
                if let Some(p) = self.closed.pop() {
                    self.add_tab(p, cx)
                }
            }
            Cmd::NextTab => self.to_tab((self.tab + 1) % self.tabs.len(), cx),
            Cmd::PrevTab => self.to_tab((self.tab + self.tabs.len() - 1) % self.tabs.len(), cx),
            Cmd::NewWindow => {
                let at = self.pane().at.clone();
                crate::open_window(vec![at], vec![], None, cx)
            }
            Cmd::Split => {
                if self.picker.is_none() {
                    self.split(None, cx)
                }
            }
            Cmd::OtherSide => {
                let t = &mut self.tabs[self.tab];
                if t.panes.len() == 2 {
                    t.on = 1 - t.on;
                    self.chosen(cx)
                }
            }
            Cmd::Grid => self.look(|l| l.view = View::Grid, cx),
            Cmd::List => self.look(|l| l.view = View::List, cx),
            Cmd::Columns => {
                if self.picker.is_none() {
                    self.look(|l| l.view = View::Columns, cx)
                }
            }
            Cmd::Tree => self.look(|l| l.view = View::Tree, cx),
            Cmd::ZoomIn => self.zoom(16., cx),
            Cmd::ZoomOut => self.zoom(-16., cx),
            Cmd::ZoomReset => self.look(|l| l.zoom = Look::default().zoom, cx),
            Cmd::Hidden => set_conf(cx, |c| c.hidden = !c.hidden),
            Cmd::Sidebar => set_conf(cx, |c| c.sidebar = !c.sidebar),
            Cmd::Inspector => {
                set_conf(cx, |c| c.inspector = !c.inspector);
                self.inspect_for = None;
                self.chosen(cx)
            }
            Cmd::Terminal => {
                if let Some(d) = self.pane().here().or_else(|| {
                    paths
                        .first()
                        .and_then(|p| p.parent().map(Path::to_path_buf))
                }) {
                    self.terminal(d, cx)
                }
            }
            Cmd::Connect => self.connect_dialog("", window, cx),
            Cmd::Settings => self.dialog(Dialog::Settings, window, cx),
            Cmd::Keys => self.dialog(Dialog::Keys, window, cx),
            Cmd::Jobs => {
                self.jobs_open = !self.jobs_open;
                cx.notify()
            }
            Cmd::SortName => self.look(
                |l| {
                    l.sort = SortBy::Name;
                    l.desc = false
                },
                cx,
            ),
            Cmd::SortSize => self.look(
                |l| {
                    l.sort = SortBy::Size;
                    l.desc = true
                },
                cx,
            ),
            Cmd::SortModified => self.look(
                |l| {
                    l.sort = SortBy::Modified;
                    l.desc = true
                },
                cx,
            ),
            Cmd::SortType => self.look(
                |l| {
                    l.sort = SortBy::Type;
                    l.desc = false
                },
                cx,
            ),
            Cmd::SortFlip => self.look(|l| l.desc = !l.desc, cx),
        }
        cx.notify();
    }

    // ─── keys ───

    pub fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = e.keystroke.modifiers;
        let k = e.keystroke.key.as_str();
        let mut name = String::new();
        if m.control {
            name.push_str("ctrl-")
        }
        if m.alt {
            name.push_str("alt-")
        }
        if m.shift {
            name.push_str("shift-")
        }
        // written as in the table: ctrl, alt, shift; "ctrl-shift-+" is the plus that people mean
        let name = if m.control && matches!(k, "+" | "=") {
            "ctrl-=".to_string()
        } else {
            format!("{name}{k}")
        };
        let typing = !self.focus.is_focused(window);
        if self.asking.is_some() {
            if k == "escape" {
                self.answer(ops::Answer::Stop, window, cx)
            } else if k == "enter" {
                let d = self
                    .asking
                    .as_ref()
                    .is_some_and(|j| j.ask.lock().unwrap().as_ref().is_some_and(|c| c.dirs));
                self.answer(
                    if d {
                        ops::Answer::Merge
                    } else {
                        ops::Answer::Both
                    },
                    window,
                    cx,
                )
            }
            cx.stop_propagation();
            return;
        }
        if self.menu.is_some() {
            coral::menu::key(self, k, window, cx);
            cx.stop_propagation();
            return;
        }
        if self.dialog.is_some() {
            if self.dialog_key(k, m, window, cx) {
                cx.stop_propagation()
            }
            return;
        }
        if self.quick.is_some() && self.quick_key(k, m, window, cx) {
            cx.stop_propagation();
            return;
        }
        if typing {
            // from a field only what a field has no use for
            if m.control
                && let Some(c) = cmd::by_key(&name)
                && matches!(
                    c,
                    Cmd::Palette
                        | Cmd::NewTab
                        | Cmd::CloseTab
                        | Cmd::Search
                        | Cmd::SearchInside
                        | Cmd::EditPath
                        | Cmd::NextTab
                        | Cmd::PrevTab
                        | Cmd::Settings
                )
            {
                window.focus(&self.focus, cx);
                self.run(c, window, cx);
                cx.stop_propagation()
            }
            return;
        }
        let view = self.pane().look.view;
        let cols = if view == View::Grid {
            self.pane().cols.max(1) as isize
        } else {
            1
        };
        let done = match (name.as_str(), k) {
            (_, "up") if !m.alt && !m.control => {
                self.step(-cols, m.shift, cx);
                true
            }
            (_, "down") if !m.alt && !m.control => {
                self.step(cols, m.shift, cx);
                true
            }
            (_, "left") if !m.alt && !m.control => {
                match view {
                    View::Grid => self.step(-1, m.shift, cx),
                    View::Columns => self.run(Cmd::Up, window, cx),
                    View::Tree => {
                        let p = self.pane();
                        if let Some(c) = p.cursor
                            && let Some(e) = p.order.get(c).cloned()
                        {
                            if p.open.contains(&e.path) {
                                self.toggle_branch(e.path.clone(), cx)
                            } else if let Some(i) = p
                                .order
                                .iter()
                                .position(|o| Some(o.path.as_path()) == e.path.parent())
                            {
                                self.select_only(i, cx)
                            }
                        }
                    }
                    View::List => {}
                }
                true
            }
            (_, "right") if !m.alt && !m.control => {
                let c = self
                    .pane()
                    .cursor
                    .and_then(|c| self.pane().order.get(c).cloned());
                match (view, c) {
                    (View::Grid, _) => self.step(1, m.shift, cx),
                    (View::Columns, None) => self.step(1, false, cx),
                    (View::Columns, Some(e)) if e.dir => {
                        self.open_item(e, window, cx);
                        self.pane_mut().want = None;
                        let id = self.pane().id;
                        cx.spawn(async move |this, cx| {
                            for _ in 0..20 {
                                cx.background_executor()
                                    .timer(Duration::from_millis(15))
                                    .await;
                                let d = this.update(cx, |s, cx| {
                                    if s.pane().id == id && !s.pane().loading {
                                        if s.pane().cursor.is_none() && !s.pane().order.is_empty() {
                                            s.select_only(0, cx)
                                        }
                                        true
                                    } else {
                                        false
                                    }
                                });
                                if d.unwrap_or(true) {
                                    return;
                                }
                            }
                        })
                        .detach()
                    }
                    (View::Tree, Some(e)) if e.dir => {
                        if !self.pane().open.contains(&e.path) {
                            self.toggle_branch(e.path.clone(), cx)
                        } else {
                            self.step(1, false, cx)
                        }
                    }
                    _ => {}
                }
                true
            }
            (_, "home") if !m.alt => {
                let n = self.pane().order.len();
                if n > 0 {
                    let id = self.pane().id;
                    self.click(
                        id,
                        0,
                        Modifiers {
                            shift: m.shift,
                            ..Default::default()
                        },
                        cx,
                    );
                    self.pane().reveal(0)
                }
                true
            }
            (_, "end") if !m.alt => {
                let n = self.pane().order.len();
                if n > 0 {
                    let id = self.pane().id;
                    self.click(
                        id,
                        n - 1,
                        Modifiers {
                            shift: m.shift,
                            ..Default::default()
                        },
                        cx,
                    );
                    self.pane().reveal(n - 1)
                }
                true
            }
            (_, "pageup" | "pagedown") if !m.control => {
                let p = self.pane();
                let h = f32::from(p.bounds.get().size.height);
                let n = (h / crate::view::row_height(p)).floor().max(1.) as isize * cols;
                let n = n.min(p.order.len() as isize - 1).max(1);
                let c = p.cursor.unwrap_or(0) as isize;
                let to = if k == "pageup" {
                    (c - n).max(0)
                } else {
                    (c + n).min(p.order.len() as isize - 1).max(0)
                } as usize;
                if !p.order.is_empty() {
                    let id = p.id;
                    self.click(
                        id,
                        to,
                        Modifiers {
                            shift: m.shift,
                            ..Default::default()
                        },
                        cx,
                    );
                    self.pane().reveal(to)
                }
                true
            }
            ("escape", _) => {
                if self.search.is_some() || matches!(self.pane().at, Place::Search { .. }) {
                    self.end_search(cx)
                } else if self.filter.is_some() {
                    self.filter = None;
                    let id = self.pane().id;
                    self.pane_mut().filter.clear();
                    self.arrange_one(id, cx)
                } else if self.jobs_open {
                    self.jobs_open = false
                } else if self.picker.is_some() {
                    self.pick_cancel(window, cx)
                } else {
                    self.pane_mut().sel.clear();
                    self.cutting.clear();
                    self.chosen(cx)
                }
                true
            }
            // a space inside of a word that is being typed
            ("space", _)
                if !self.typed.0.is_empty()
                    && self.typed.1.elapsed() < Duration::from_millis(900) =>
            {
                self.type_ahead(" ", cx);
                true
            }
            _ => match cmd::by_key(&name) {
                Some(Cmd::OtherSide) if self.other().is_none() => {
                    if self.picker.is_some() {
                        self.pick_name_focus(window, cx)
                    }
                    true
                }
                Some(c) => {
                    self.run(c, window, cx);
                    true
                }
                None => match &e.keystroke.key_char {
                    Some(t)
                        if !m.control
                            && !m.alt
                            && !m.platform
                            && !t.trim().is_empty()
                            && !t.chars().any(char::is_control) =>
                    {
                        self.type_ahead(&t.clone(), cx);
                        true
                    }
                    _ => false,
                },
            },
        };
        if done {
            cx.notify();
            cx.stop_propagation()
        }
    }
}

/// folders that a half typed path may mean
pub fn complete(t: &str) -> Vec<PathBuf> {
    if t.contains("://") {
        return vec![];
    }
    let p = model::expand(t);
    let (dir, start) = if t.ends_with('/') {
        (p, String::new())
    } else {
        (
            p.parent().map(Path::to_path_buf).unwrap_or_default(),
            p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase(),
        )
    };
    let mut v: Vec<PathBuf> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_lowercase();
            n.starts_with(&start) && (start.starts_with('.') || !n.starts_with('.'))
        })
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    v.sort_by(|a, b| model::natural(&a.to_string_lossy(), &b.to_string_lossy()));
    v.truncate(8);
    v
}
