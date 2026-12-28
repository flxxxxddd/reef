//! what the window knows and does; how it is drawn is in view.rs
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use coral::menu::{Act, Menu, MenuItem, Menus};
use coral::model::{self, Entry, Item, SortBy};
use coral::theme::Theme;
use coral::{off, store, thumbs, trash};
use gpui::*;
use image::DynamicImage;
use notify::Watcher;
use serde::{Deserialize, Serialize};

use crate::edit::{self, Mark, Shot, Step, Tool};

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Memory {
    pub size: Option<(f32, f32)>,
    pub strip: bool,
    pub info: bool,
    pub sort: SortBy,
    pub desc: bool,
    pub color: usize,
    pub width: usize,
    pub kind: usize,
    pub quality: u8,
    pub scale: u32,
}
impl Default for Memory {
    fn default() -> Self {
        Memory {
            size: None,
            strip: true,
            info: false,
            sort: SortBy::Name,
            desc: false,
            color: 0,
            width: 1,
            kind: 2,
            quality: 85,
            scale: 100,
        }
    }
}

pub fn memory_file() -> PathBuf {
    store::state_dir("pearl").join("memory.json")
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Look,
    Crop { r: [f32; 4], ratio: Option<f32> },
    Draw,
}

pub enum Drag {
    Pan {
        from: Point<Pixels>,
        shift: (f32, f32),
    },
    Frame {
        gx: i8,
        gy: i8,
        from: Point<Pixels>,
        r: [f32; 4],
    },
}

pub struct Toast {
    pub id: u64,
    pub text: String,
    pub icon: &'static str,
    pub bad: bool,
    pub act: Option<(&'static str, Act<Photos>)>,
    pub gone: bool,
}

pub const COLORS: [[u8; 3]; 7] = [
    [255, 69, 58],
    [255, 159, 10],
    [255, 214, 10],
    [48, 209, 88],
    [10, 132, 255],
    [255, 255, 255],
    [20, 20, 22],
];
/// parts of the longer side
pub const WIDTHS: [f32; 3] = [0.0025, 0.005, 0.01];

pub struct Photos {
    pub focus: FocusHandle,
    pub items: Vec<Item>,
    pub at: usize,
    pub way: f32,
    /// only these, when several were given
    only: Option<Vec<PathBuf>>,
    dir: Option<PathBuf>,
    pub loading: bool,
    shots: HashMap<PathBuf, (i64, Option<Shot>)>,
    asked: HashSet<(PathBuf, i64)>,
    pub stage: Rc<Cell<Bounds<Pixels>>>,
    pub dots: f32,
    pub zoom: f32,
    pub shift: (f32, f32),
    pub drag: Option<Drag>,
    pub mode: Mode,
    pub steps: Vec<Step>,
    pub undone: Vec<Step>,
    base: Option<Arc<DynamicImage>>,
    made: Option<Shot>,
    turn: u64,
    /// drawn already, but not in the picture yet
    pub wet: Vec<Mark>,
    pub live: Option<Mark>,
    pub tool: Tool,
    pub menu: Option<Menu<Photos>>,
    pub toast: Option<Toast>,
    /// there are changes, and this wants to happen
    pub ask: Option<Act<Photos>>,
    pub busy: bool,
    /// the sheet of formats is open; whether all the pictures are meant
    pub export: Option<bool>,
    /// done, of how many, and the way to stop it
    pub work: Option<(usize, usize, Arc<std::sync::atomic::AtomicBool>)>,
    gone: Option<(PathBuf, PathBuf)>,
    pub facts: Option<(PathBuf, Vec<(&'static str, String)>)>,
    pub mem: Memory,
    pub near_top: bool,
    next: u64,
    changes: async_channel::Sender<()>,
    watch: Option<notify::RecommendedWatcher>,
    _tasks: Vec<Task<()>>,
    _subs: Vec<Subscription>,
}

impl Menus for Photos {
    fn menu(&mut self) -> &mut Option<Menu<Photos>> {
        &mut self.menu
    }
}

fn collect(
    dir: Option<&Path>,
    only: Option<&[PathBuf]>,
    first: Option<&Path>,
    by: SortBy,
    desc: bool,
) -> Vec<Item> {
    if let Some(v) = only {
        return v
            .iter()
            .filter_map(|p| Entry::read(p))
            .filter(|e| !e.dir && !e.broken)
            .map(Arc::new)
            .collect();
    }
    let mut v = dir.and_then(|d| model::list(d).ok()).unwrap_or_default();
    v.retain(|e| {
        !e.dir
            && !e.broken
            && (first == Some(e.path.as_path()) || !e.hidden && edit::opens(&e.name))
    });
    model::sort(&mut v, by, desc, false);
    v
}

impl Photos {
    pub fn new(
        paths: Vec<PathBuf>,
        mem: Memory,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Photos {
        let (tx, rx) = async_channel::unbounded();
        let (mut dir, mut only, mut first) = (None, None, None);
        match &paths[..] {
            [] => {
                dir = Some(
                    store::user_dir("PICTURES")
                        .filter(|d| d.is_dir())
                        .unwrap_or_else(model::home),
                )
            }
            [p] if p.is_dir() => dir = Some(p.clone()),
            [p] => {
                dir = p.parent().map(Path::to_path_buf);
                first = Some(p.clone())
            }
            _ => only = Some(paths.into_iter().filter(|p| !p.is_dir()).collect()),
        }
        let mut s = Photos {
            focus: cx.focus_handle(),
            items: vec![],
            at: 0,
            way: 0.,
            only,
            dir,
            loading: true,
            shots: HashMap::new(),
            asked: HashSet::new(),
            stage: Default::default(),
            dots: 1.,
            zoom: 1.,
            shift: (0., 0.),
            drag: None,
            mode: Mode::Look,
            steps: vec![],
            undone: vec![],
            base: None,
            made: None,
            turn: 0,
            wet: vec![],
            live: None,
            tool: Tool::Pen,
            menu: None,
            toast: None,
            ask: None,
            busy: false,
            export: None,
            work: None,
            gone: None,
            facts: None,
            mem,
            near_top: false,
            next: 0,
            changes: tx,
            watch: None,
            _tasks: vec![],
            _subs: vec![
                cx.observe_global::<Theme>(|_, cx| cx.notify()),
                coral::theme::follow(window, cx),
            ],
        };
        // the one that was asked for is there before the folder is read
        if let Some(e) = first.as_deref().and_then(Entry::read).filter(|e| !e.dir) {
            s.items = vec![Arc::new(e)];
            s.loading = false;
            s.arrive(cx)
        }
        if let Some(d) = &s.dir {
            let tx = s.changes.clone();
            s.watch = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
                if e.is_ok_and(|e| !matches!(e.kind, notify::EventKind::Access(_))) {
                    tx.try_send(()).ok();
                }
            })
            .ok();
            if let Some(w) = &mut s.watch {
                w.watch(d, notify::RecursiveMode::NonRecursive).ok();
            }
        }
        s._tasks.push(cx.spawn(async move |this, cx| {
            while rx.recv().await.is_ok() {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                while rx.try_recv().is_ok() {}
                if this.update(cx, |s, cx| s.relist(None, cx)).is_err() {
                    break;
                }
            }
        }));
        s.relist(first, cx);
        window.focus(&s.focus, cx);
        s
    }

    pub fn item(&self) -> Option<&Item> {
        self.items.get(self.at)
    }

    /// what is on the screen: changed or as it is. The outer nothing: still read, the inner: can't be read
    pub fn shown(&self) -> Option<Option<Shot>> {
        if let Some(m) = &self.made {
            return Some(Some(m.clone()));
        }
        self.item()
            .and_then(|e| self.shots.get(&e.path))
            .map(|s| s.1.clone())
    }
    pub fn shot(&self) -> Option<Shot> {
        self.shown().flatten()
    }

    pub fn remember(&mut self, f: impl FnOnce(&mut Memory)) {
        f(&mut self.mem);
        if !cfg!(test) {
            store::write(&memory_file(), &self.mem)
        }
    }

    // ─── the folder ───

    pub fn relist(&mut self, want: Option<PathBuf>, cx: &mut Context<Self>) {
        let (dir, only, by, desc) = (
            self.dir.clone(),
            self.only.clone(),
            self.mem.sort,
            self.mem.desc,
        );
        let keep = want.or_else(|| self.item().map(|e| e.path.clone()));
        cx.spawn(async move |this, cx| {
            let k = keep.clone();
            let v =
                off(move || collect(dir.as_deref(), only.as_deref(), k.as_deref(), by, desc)).await;
            this.update(cx, |s, cx| {
                // another one may have been chosen while the disk was read
                let now = s.item().map(|e| e.path.clone());
                let find = |p: &Option<PathBuf>| {
                    p.as_ref().and_then(|p| v.iter().position(|e| &e.path == p))
                };
                let there = find(&now)
                    .filter(|_| s.dirty())
                    .or_else(|| find(&keep))
                    .or_else(|| find(&now));
                s.loading = false;
                if there.is_none() && s.dirty() {
                    return;
                }
                s.at = there.unwrap_or(s.at.min(v.len().saturating_sub(1)));
                s.items = v;
                if s.item().map(|e| &e.path) != now.as_ref() {
                    s.still()
                }
                s.arrive(cx);
            })
            .ok();
        })
        .detach();
    }

    pub fn dirty(&self) -> bool {
        !self.steps.is_empty() || self.busy
    }

    /// everything about the last picture is over
    fn still(&mut self) {
        (self.zoom, self.shift, self.drag, self.mode, self.live) =
            (1., (0., 0.), None, Mode::Look, None);
        self.steps.clear();
        self.undone.clear();
        self.wet.clear();
        self.base = None;
        self.made = None;
        self.turn += 1;
    }

    pub fn show(&mut self, i: usize, cx: &mut Context<Self>) {
        if i >= self.items.len() || i == self.at && !self.dirty() {
            return;
        }
        self.way = if i > self.at { 1. } else { -1. };
        self.at = i;
        self.still();
        self.arrive(cx);
    }

    /// the picture, its neighbours, and what is known about it
    fn arrive(&mut self, cx: &mut Context<Self>) {
        let near: Vec<Item> = [0isize, 1, -1]
            .iter()
            .filter_map(|d| self.items.get(self.at.checked_add_signed(*d)?).cloned())
            .collect();
        let keep: HashSet<PathBuf> = near.iter().map(|e| e.path.clone()).collect();
        let far: Vec<PathBuf> = self
            .shots
            .keys()
            .filter(|p| !keep.contains(*p))
            .cloned()
            .collect();
        for p in far {
            if let Some((_, Some(s))) = self.shots.remove(&p) {
                cx.drop_image(s.img, None)
            }
        }
        for e in near {
            let key = (e.path.clone(), e.mtime);
            if self.shots.get(&e.path).is_some_and(|s| s.0 == e.mtime)
                || !self.asked.insert(key.clone())
            {
                continue;
            }
            cx.spawn(async move |this, cx| {
                let p = key.0.clone();
                let r =
                    off(move || std::panic::catch_unwind(|| edit::look(&p)).ok().flatten()).await;
                this.update(cx, |s, cx| {
                    s.asked.remove(&key);
                    let near = s
                        .items
                        .iter()
                        .position(|e| e.path == key.0)
                        .is_some_and(|i| i.abs_diff(s.at) <= 1);
                    let old = if near {
                        s.shots.insert(key.0, (key.1, r))
                    } else {
                        r.map(|r| (0, Some(r)))
                    };
                    if let Some((_, Some(o))) = old {
                        cx.drop_image(o.img, None)
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        self.learn(cx);
        cx.notify();
    }

    pub fn learn(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.item().filter(|_| self.mem.info).cloned() else {
            return;
        };
        if self.facts.as_ref().is_some_and(|f| f.0 == e.path) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let p = e.path.clone();
            let v = off(move || facts(&p)).await;
            this.update(cx, |s, cx| {
                if s.item().is_some_and(|i| i.path == e.path) {
                    s.facts = Some((e.path.clone(), v));
                    cx.notify()
                }
            })
            .ok();
        })
        .detach();
    }

    // ─── size and place ───

    /// how large the whole picture is on the screen
    pub fn fit(&self) -> f32 {
        let Some(s) = self.shot() else { return 1. };
        let b = self.stage.get().size;
        let pad = if matches!(self.mode, Mode::Crop { .. }) {
            60.
        } else {
            16.
        };
        ((f32::from(b.width) - pad) / s.w as f32)
            .min((f32::from(b.height) - pad) / s.h as f32)
            .min(1. / self.dots)
            .max(0.0001)
    }

    /// `to` is the pointer, which stays over the same place
    pub fn zoom_to(&mut self, z: f32, to: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let most = (32. / self.dots / self.fit()).max(1.);
        let z = z.clamp(1., most);
        let c = self.stage.get().center();
        let p = to
            .map(|p| (f32::from(p.x - c.x), f32::from(p.y - c.y)))
            .unwrap_or((0., 0.));
        let k = z / self.zoom;
        self.shift = (
            p.0 - (p.0 - self.shift.0) * k,
            p.1 - (p.1 - self.shift.1) * k,
        );
        self.zoom = z;
        self.hold();
        cx.notify();
    }

    /// it does not leave the window
    fn hold(&mut self) {
        let Some(s) = self.shot() else { return };
        let (b, k) = (self.stage.get().size, self.fit() * self.zoom);
        let room = |n: u32, seen: Pixels| ((n as f32 * k - f32::from(seen)) / 2.).max(0.);
        let (x, y) = (room(s.w, b.width), room(s.h, b.height));
        self.shift = (self.shift.0.clamp(-x, x), self.shift.1.clamp(-y, y));
    }

    /// a place on the screen, in the pixels of the picture
    pub fn inside(&self, p: Point<Pixels>) -> (f32, f32) {
        let Some(s) = self.shot() else {
            return (0., 0.);
        };
        let (c, k) = (self.stage.get().center(), self.fit() * self.zoom);
        (
            (f32::from(p.x - c.x) - self.shift.0) / k + s.w as f32 / 2.,
            (f32::from(p.y - c.y) - self.shift.1) / k + s.h as f32 / 2.,
        )
    }

    // ─── the hand ───

    pub fn down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let Some(s) = self.shot() else { return };
        let p = self.inside(e.position);
        match self.mode {
            Mode::Look if e.click_count == 2 => {
                let one = 1. / self.dots / self.fit();
                let z = if self.zoom > 1.01 {
                    1.
                } else if one > 1.05 {
                    one
                } else {
                    2.5
                };
                self.zoom_to(z, Some(e.position), cx)
            }
            Mode::Look => {
                self.drag = Some(Drag::Pan {
                    from: e.position,
                    shift: self.shift,
                })
            }
            Mode::Crop { r, .. } => {
                let near = 16. / (self.fit() * self.zoom);
                let [x, y, w, h] = r;
                if p.0 < x - near || p.0 > x + w + near || p.1 < y - near || p.1 > y + h + near {
                    return;
                }
                let side = |v: f32, a: f32, b: f32| {
                    let (l, r) = ((v - a).abs(), (v - b).abs());
                    if l.min(r) > near.min((b - a) / 2.) {
                        0
                    } else if l < r {
                        -1
                    } else {
                        1
                    }
                };
                self.drag = Some(Drag::Frame {
                    gx: side(p.0, x, x + w),
                    gy: side(p.1, y, y + h),
                    from: e.position,
                    r,
                });
            }
            Mode::Draw if !self.busy => {
                self.live = Some(Mark {
                    tool: self.tool,
                    points: vec![p],
                    color: COLORS[self.mem.color % COLORS.len()],
                    width: (s.w.max(s.h) as f32
                        * WIDTHS[self.mem.width % 3]
                        * if self.tool == Tool::Marker { 4. } else { 1. })
                    .max(2.),
                })
            }
            Mode::Draw => {}
        }
        cx.notify();
    }

    pub fn moved(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let top = e.position.y < px(64.);
        if top != self.near_top {
            self.near_top = top;
            cx.notify()
        }
        if e.pressed_button != Some(MouseButton::Left) {
            if self.drag.is_some() || self.live.is_some() {
                self.up(cx)
            }
            return;
        }
        let p = self.inside(e.position);
        if let Some(m) = &mut self.live {
            match m.tool {
                Tool::Pen | Tool::Marker => m.points.push(p),
                _ => {
                    m.points.truncate(1);
                    m.points.push(p)
                }
            }
            cx.notify();
            return;
        }
        let k = self.fit() * self.zoom;
        let d = |from: Point<Pixels>| {
            (
                f32::from(e.position.x - from.x),
                f32::from(e.position.y - from.y),
            )
        };
        match &self.drag {
            Some(Drag::Pan { from, shift }) => {
                let d = d(*from);
                self.shift = (shift.0 + d.0, shift.1 + d.1);
                self.hold()
            }
            Some(Drag::Frame { gx, gy, from, r }) => {
                let (d, gx, gy, r0) = (d(*from), *gx, *gy, *r);
                let Some(s) = self.shot() else { return };
                if let Mode::Crop { r, ratio } = &mut self.mode {
                    *r = edit::pull(
                        r0,
                        gx,
                        gy,
                        (d.0 / k, d.1 / k),
                        *ratio,
                        s.w as f32,
                        s.h as f32,
                    )
                }
            }
            None => return,
        }
        cx.notify();
    }

    pub fn up(&mut self, cx: &mut Context<Self>) {
        self.drag = None;
        if let Some(m) = self.live.take() {
            // a press without a way draws a dot, but no empty box
            if m.points.len() > 1 || matches!(m.tool, Tool::Pen | Tool::Marker) {
                self.wet.push(m.clone());
                self.change(Step::Draw(m), cx)
            }
        }
        cx.notify();
    }

    // ─── changes ───

    fn can_change(&mut self, cx: &mut Context<Self>) -> bool {
        match self.shot() {
            _ if self.busy => false,
            Some(s) if s.moves => {
                self.say(
                    "a picture that moves can't be changed here",
                    "movie",
                    false,
                    None,
                    cx,
                );
                false
            }
            s => s.is_some(),
        }
    }

    pub fn change(&mut self, s: Step, cx: &mut Context<Self>) {
        if !self.can_change(cx) {
            return;
        }
        self.steps.push(s);
        self.undone.clear();
        self.remake(cx);
    }

    fn remake(&mut self, cx: &mut Context<Self>) {
        self.turn += 1;
        cx.notify();
        if self.steps.is_empty() {
            self.made = None;
            self.wet.clear();
            self.hold();
            return;
        }
        let Some(e) = self.item().cloned() else {
            return;
        };
        let (turn, steps, base) = (self.turn, self.steps.clone(), self.base.clone());
        cx.spawn(async move |this, cx| {
            let r = off(move || {
                let b = base.or_else(|| edit::read(&e.path).map(Arc::new))?;
                let s = edit::shot(&edit::apply((*b).clone(), &steps));
                Some((b, s))
            })
            .await;
            this.update(cx, |s, cx| {
                if s.turn != turn {
                    return;
                }
                match r {
                    Some((b, shot)) => {
                        s.base = Some(b);
                        s.wet.clear();
                        if let Some(o) = s.made.replace(shot) {
                            cx.drop_image(o.img, None)
                        }
                        s.hold()
                    }
                    None => {
                        s.still();
                        s.say(
                            "this picture can't be changed",
                            "alert-triangle",
                            true,
                            None,
                            cx,
                        )
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// all of them thrown away
    pub fn remake_none(&mut self, cx: &mut Context<Self>) {
        self.steps.clear();
        self.undone.clear();
        self.remake(cx)
    }

    pub fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if let Some(s) = self.steps.pop() {
            self.wet.clear();
            self.undone.push(s);
            self.remake(cx);
            return;
        }
        let Some((f, was)) = self.gone.take() else {
            return;
        };
        match trash::put_back(&f, &was) {
            Ok(()) => {
                if let Some(o) = &mut self.only {
                    o.push(was.clone())
                }
                self.leave(
                    Rc::new(move |s, _, cx| s.relist(Some(was.clone()), cx)),
                    window,
                    cx,
                );
                self.say("it is back", "arrow-back-up", false, None, cx)
            }
            Err(e) => self.say(e.to_string(), "alert-triangle", true, None, cx),
        }
    }

    pub fn redo(&mut self, cx: &mut Context<Self>) {
        if !self.busy
            && let Some(s) = self.undone.pop()
        {
            self.steps.push(s);
            self.remake(cx)
        }
    }

    pub fn begin_crop(&mut self, cx: &mut Context<Self>) {
        if !self.can_change(cx) {
            return;
        }
        let Some(s) = self.shot() else { return };
        (self.zoom, self.shift) = (1., (0., 0.));
        self.mode = Mode::Crop {
            r: edit::whole(None, s.w as f32, s.h as f32),
            ratio: None,
        };
        cx.notify();
    }

    pub fn take_crop(&mut self, cx: &mut Context<Self>) {
        let (
            Mode::Crop {
                r: [x, y, w, h], ..
            },
            Some(s),
        ) = (self.mode, self.shot())
        else {
            return;
        };
        self.mode = Mode::Look;
        let (x, y) = (
            (x.round().max(0.) as u32).min(s.w - 1),
            (y.round().max(0.) as u32).min(s.h - 1),
        );
        let (w, h) = (
            (w.round().max(1.) as u32).min(s.w - x),
            (h.round().max(1.) as u32).min(s.h - y),
        );
        if (w, h) != (s.w, s.h) {
            self.change(Step::Crop { x, y, w, h }, cx)
        }
        cx.notify();
    }

    pub fn begin_draw(&mut self, cx: &mut Context<Self>) {
        if self.can_change(cx) {
            self.mode = if self.mode == Mode::Draw {
                Mode::Look
            } else {
                Mode::Draw
            };
            cx.notify()
        }
    }

    pub fn save(
        &mut self,
        over: bool,
        then: Option<Act<Self>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.steps.is_empty() || self.busy {
            return;
        }
        let Some(e) = self.item().cloned() else {
            return;
        };
        let (base, steps) = (self.base.clone(), self.steps.clone());
        self.busy = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let p = e.path.clone();
            let r = off(move || {
                let b = base
                    .map(|b| (*b).clone())
                    .or_else(|| edit::read(&p))
                    .ok_or("this picture can't be read")?;
                let i = edit::apply(b, &steps);
                let to = edit::save(&i, &p, over)?;
                Ok::<_, String>((Entry::read(&to).map_or(0, |e| e.mtime), edit::shot(&i), to))
            })
            .await;
            this.update_in(cx, |s, w, cx| {
                s.busy = false;
                match r {
                    Ok((mtime, shot, to)) => {
                        s.still();
                        s.facts = None;
                        let name = to
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        if let Some(o) = &mut s.only
                            && !o.contains(&to)
                        {
                            o.push(to.clone())
                        }
                        s.shots.insert(to.clone(), (mtime, Some(shot)));
                        s.say(
                            if over && to.file_name() == e.path.file_name() {
                                "saved, the old one is in the trash".into()
                            } else {
                                format!("saved as “{name}”")
                            },
                            "check",
                            false,
                            None,
                            cx,
                        );
                        match then {
                            Some(f) => f(s, w, cx),
                            None => {
                                let to = e.path.with_file_name(name);
                                s.relist(Some(to), cx)
                            }
                        }
                    }
                    Err(e) => s.say(format!("not saved: {e}"), "alert-triangle", true, None, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn begin_export(&mut self, cx: &mut Context<Self>) {
        if self.item().is_some() && self.work.is_none() && !self.busy {
            self.mode = Mode::Look;
            self.export = Some(false);
            cx.notify()
        }
    }

    pub fn convert(&mut self, cx: &mut Context<Self>) {
        let (Some(all), None, Some(e)) = (self.export.take(), &self.work, self.item().cloned())
        else {
            return;
        };
        let o = edit::Out {
            kind: self.mem.kind,
            quality: self.mem.quality,
            scale: self.mem.scale,
        };
        self.remember(|_| {});
        let items = if all {
            self.items.clone()
        } else {
            vec![e.clone()]
        };
        let (base, steps, n) = (self.base.clone(), self.steps.clone(), items.len());
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.work = Some((0, n, stop.clone()));
        cx.notify();
        let (tx, rx) = async_channel::unbounded();
        std::thread::spawn(move || {
            for i in items {
                if stop.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                let home = i.path.parent().unwrap_or(Path::new("/"));
                // many of them get a folder of their own
                let dir = if all {
                    home.join(edit::KINDS[o.kind % edit::KINDS.len()].0)
                } else {
                    home.to_path_buf()
                };
                let r = std::fs::create_dir_all(&dir)
                    .map_err(|e| e.to_string())
                    .and_then(|_| {
                        let mine = i.path == e.path;
                        std::panic::catch_unwind(|| {
                            edit::export(
                                &i.path,
                                base.as_ref().filter(|_| mine).map(|b| (**b).clone()),
                                if mine { &steps } else { &[] },
                                o,
                                &dir,
                            )
                        })
                        .unwrap_or(Err("this picture can't be read".into()))
                    });
                if tx.send_blocking(r).is_err() {
                    return;
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let (mut good, mut bad): (Vec<PathBuf>, Vec<String>) = (vec![], vec![]);
            while let Ok(r) = rx.recv().await {
                match r {
                    Ok(p) => good.push(p),
                    Err(e) => bad.push(e),
                }
                let k = good.len() + bad.len();
                this.update(cx, |s, cx| {
                    if let Some(w) = &mut s.work {
                        w.0 = k
                    }
                    cx.notify()
                })
                .ok();
            }
            this.update(cx, |s, cx| {
                s.work = None;
                let name = |p: &Path| {
                    p.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                };
                match (good.first(), bad.first()) {
                    (None, Some(e)) => {
                        s.say(format!("not saved: {e}"), "alert-triangle", true, None, cx)
                    }
                    (Some(p), _) if !all => {
                        s.say(format!("saved as “{}”", name(p)), "check", false, None, cx)
                    }
                    (Some(p), b) => s.say(
                        format!(
                            "{} in the folder “{}”{}",
                            model::plural(good.len(), "picture"),
                            name(p.parent().unwrap_or(p)),
                            if b.is_some() {
                                format!(", {} did not work", bad.len())
                            } else {
                                String::new()
                            }
                        ),
                        "check",
                        b.is_some(),
                        None,
                        cx,
                    ),
                    _ => s.say("stopped", "x", false, None, cx),
                }
                if !all {
                    s.relist(None, cx)
                }
            })
            .ok();
        })
        .detach();
    }

    /// asks first when there is something to lose
    pub fn leave(&mut self, act: Act<Self>, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.steps.is_empty() {
            act(self, window, cx)
        } else {
            self.menu = None;
            self.ask = Some(act)
        }
        cx.notify();
    }

    pub fn go(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if i < self.items.len() && i != self.at {
            self.leave(Rc::new(move |s, _, cx| s.show(i, cx)), window, cx)
        }
    }
    pub fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.at.checked_add_signed(by) {
            self.go(i, window, cx)
        }
    }

    pub fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.busy {
            return false;
        }
        if self.work.is_some() {
            self.say(
                "pictures are still being written",
                "download",
                false,
                None,
                cx,
            );
            return false;
        }
        if !self.steps.is_empty() {
            self.ask = Some(Rc::new(|s, w, cx| s.close(w, cx)));
            cx.notify();
            return false;
        }
        if !window.is_fullscreen() {
            let s = window.viewport_size();
            self.remember(|m| m.size = Some((f32::from(s.width), f32::from(s.height))))
        }
        true
    }
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_close(window, cx) {
            window.remove_window()
        }
    }

    // ─── the file ───

    pub fn throw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(
            Rc::new(|s, _, cx| {
                let Some(e) = s.item().cloned() else { return };
                match trash::trash(&e.path) {
                    Ok(f) => {
                        s.gone = Some((f, e.path.clone()));
                        s.items.remove(s.at);
                        if let Some(o) = &mut s.only {
                            o.retain(|p| *p != e.path)
                        }
                        if s.at >= s.items.len() {
                            s.at = s.items.len().saturating_sub(1);
                            s.way = -1.
                        } else {
                            s.way = 1.
                        }
                        s.still();
                        s.arrive(cx);
                        s.say(
                            format!("“{}” in the trash", e.name),
                            "trash",
                            false,
                            Some(("undo", Rc::new(|s, w, cx| s.undo(w, cx)))),
                            cx,
                        );
                    }
                    Err(x) => s.say(x.to_string(), "alert-triangle", true, None, cx),
                }
            }),
            window,
            cx,
        );
    }

    /// the picture itself, with the changes, for any program
    pub fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.item().cloned() else {
            return;
        };
        let (base, steps) = (self.base.clone(), self.steps.clone());
        cx.spawn(async move |this, cx| {
            let r = off(move || {
                let i = edit::apply(
                    base.map(|b| (*b).clone())
                        .or_else(|| edit::read(&e.path))
                        .ok_or("this picture can't be read")?,
                    &steps,
                );
                let mut b = std::io::Cursor::new(vec![]);
                i.write_to(&mut b, image::ImageFormat::Png)
                    .or_else(|_| {
                        b.get_mut().clear();
                        b.set_position(0);
                        DynamicImage::from(i.to_rgba8()).write_to(&mut b, image::ImageFormat::Png)
                    })
                    .map_err(|e| e.to_string())?;
                let mut p = Command::new("wl-copy")
                    .args(["-t", "image/png"])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .map_err(|e| format!("wl-copy: {e}"))?;
                p.stdin
                    .take()
                    .unwrap()
                    .write_all(b.get_ref())
                    .map_err(|e| e.to_string())?;
                if p.wait().is_ok_and(|s| s.success()) {
                    Ok(())
                } else {
                    Err("the clipboard did not take it".to_string())
                }
            })
            .await;
            this.update(cx, |s, cx| match r {
                Ok(()) => s.say("the picture is in the clipboard", "copy", false, None, cx),
                Err(e) => s.say(e, "alert-triangle", true, None, cx),
            })
            .ok();
        })
        .detach();
    }

    fn start(&mut self, prog: &str, args: &[&str], done: &str, cx: &mut Context<Self>) {
        let Some(e) = self.item() else { return };
        let r = Command::new(prog)
            .args(args)
            .arg(&e.path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match r {
            Ok(mut c) => {
                std::thread::spawn(move || c.wait());
                if !done.is_empty() {
                    self.say(done, "check", false, None, cx)
                }
            }
            Err(e) => self.say(format!("{prog}: {e}"), "alert-triangle", true, None, cx),
        }
    }

    pub fn more(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let (by, desc) = (self.mem.sort, self.mem.desc);
        let mut m: Vec<MenuItem<Self>> = vec![];
        if self.item().is_some() {
            m.extend([
                MenuItem::act(
                    "copy the picture",
                    "copy",
                    "ctrl c",
                    |s: &mut Self, _, cx| s.copy(cx),
                ),
                MenuItem::act(
                    "save as another format…",
                    "download",
                    "e",
                    |s: &mut Self, _, cx| s.begin_export(cx),
                ),
                MenuItem::act("mirror", "flip-vertical", "m", |s: &mut Self, _, cx| {
                    s.change(Step::Mirror, cx)
                }),
                MenuItem::act(
                    "turn to the left",
                    "arrow-back-up",
                    "shift r",
                    |s: &mut Self, _, cx| s.change(Step::Turn(3), cx),
                ),
                MenuItem::Line,
                MenuItem::act(
                    "show in its folder",
                    "folder-open",
                    "",
                    |s: &mut Self, _, cx| {
                        if let Some(e) = s.item()
                            && let Err(e) = coral::desktop::show(&e.path)
                        {
                            s.say(e, "alert-triangle", true, None, cx)
                        }
                    },
                ),
            ]);
            if coral::desktop::wallpaper() {
                m.push(MenuItem::act(
                    "set as the wallpaper",
                    "wallpaper",
                    "",
                    |s: &mut Self, _, cx| {
                        s.start(
                            "theme",
                            &["wallpaper"],
                            "the wallpaper changes, the colours follow",
                            cx,
                        )
                    },
                ))
            }
            m.push(MenuItem::Line);
        }
        let order = [
            ("by name", SortBy::Name, false),
            ("new ones first", SortBy::Modified, true),
            ("old ones first", SortBy::Modified, false),
            ("large ones first", SortBy::Size, true),
        ];
        if self.only.is_none() {
            m.push(MenuItem::More {
                title: "order".into(),
                icon: "sort-ascending",
                items: order
                    .into_iter()
                    .map(|(n, b, d)| {
                        MenuItem::check(
                            n,
                            "photo",
                            by == b && desc == d,
                            move |s: &mut Self, _, cx| {
                                s.remember(|m| {
                                    m.sort = b;
                                    m.desc = d
                                });
                                s.relist(None, cx)
                            },
                        )
                    })
                    .collect(),
            })
        }
        m.push(MenuItem::check(
            "pictures below",
            "layout-bottombar",
            self.mem.strip,
            |s: &mut Self, _, cx| {
                s.remember(|m| m.strip = !m.strip);
                cx.notify()
            },
        ));
        m.push(MenuItem::act("whole screen", "maximize", "f", |_, w, _| {
            w.toggle_fullscreen()
        }));
        if self.item().is_some() {
            m.extend([
                MenuItem::Line,
                MenuItem::act("to the trash", "trash", "delete", |s: &mut Self, w, cx| {
                    s.throw(w, cx)
                }),
            ])
        }
        self.next += 1;
        self.menu = Some(Menu::new(at, m, self.next));
        cx.notify();
    }

    pub fn say(
        &mut self,
        text: impl Into<String>,
        icon: &'static str,
        bad: bool,
        act: Option<(&'static str, Act<Self>)>,
        cx: &mut Context<Self>,
    ) {
        self.next += 1;
        let id = self.next;
        self.toast = Some(Toast {
            id,
            text: text.into(),
            icon,
            bad,
            act,
            gone: false,
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(if bad { 8 } else { 4 }))
                .await;
            this.update(cx, |s, cx| {
                if let Some(t) = s.toast.as_mut().filter(|t| t.id == id) {
                    t.gone = true;
                    cx.notify()
                }
            })
            .ok();
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            this.update(cx, |s, cx| {
                if s.toast.as_ref().is_some_and(|t| t.id == id) {
                    s.toast = None;
                    cx.notify()
                }
            })
            .ok();
        })
        .detach();
    }

    // ─── keys ───

    pub fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (m, k) = (e.keystroke.modifiers, e.keystroke.key.as_str());
        cx.stop_propagation();
        if self.menu.is_some() {
            coral::menu::key(self, k, window, cx);
            return;
        }
        if self.ask.is_some() {
            match k {
                "escape" => {
                    self.ask = None;
                    cx.notify()
                }
                "enter" => {
                    let a = self.ask.take();
                    self.save(true, a, window, cx)
                }
                _ => {}
            }
            return;
        }
        if self.export.is_some() {
            match k {
                "escape" => {
                    self.export = None;
                    cx.notify()
                }
                "enter" => self.convert(cx),
                _ => {}
            }
            return;
        }
        if m.alt || m.platform {
            return;
        }
        match (m.control, k) {
            (true, "z") if m.shift => self.redo(cx),
            (true, "z") => self.undo(window, cx),
            (true, "y") => self.redo(cx),
            (true, "s") => self.save(!m.shift, None, window, cx),
            (true, "c") => self.copy(cx),
            (true, "w" | "q") => self.close(window, cx),
            (_, "=" | "+") => self.zoom_to(self.zoom * 1.35, None, cx),
            (_, "-") => self.zoom_to(self.zoom / 1.35, None, cx),
            (_, "0") => self.zoom_to(1., None, cx),
            (_, "1") => self.zoom_to(1. / self.dots / self.fit(), None, cx),
            (true, _) => {}
            (_, "escape") => {
                if self.live.take().is_some() {
                    cx.notify()
                } else if self.mode != Mode::Look {
                    self.mode = Mode::Look;
                    self.drag = None;
                    cx.notify()
                } else if window.is_fullscreen() {
                    window.toggle_fullscreen()
                } else {
                    self.close(window, cx)
                }
            }
            (_, "enter") if matches!(self.mode, Mode::Crop { .. }) => self.take_crop(cx),
            (_, "enter") if self.mode == Mode::Draw => {
                self.mode = Mode::Look;
                cx.notify()
            }
            (_, "f" | "f11") => window.toggle_fullscreen(),
            (_, "e") => self.begin_export(cx),
            (_, "i") => self.toggle_info(cx),
            (_, "d") => self.begin_draw(cx),
            _ if self.mode != Mode::Look => {}
            (_, "right" | "space" | "pagedown") => self.step(1, window, cx),
            (_, "left" | "backspace" | "pageup") => self.step(-1, window, cx),
            (_, "home") => self.go(0, window, cx),
            (_, "end") => self.go(self.items.len().saturating_sub(1), window, cx),
            (_, "r") => self.change(Step::Turn(if m.shift { 3 } else { 1 }), cx),
            (_, "m") => self.change(Step::Mirror, cx),
            (_, "c") => self.begin_crop(cx),
            (_, "delete") => self.throw(window, cx),
            _ => {}
        }
    }

    pub fn toggle_info(&mut self, cx: &mut Context<Self>) {
        self.remember(|m| m.info = !m.info);
        self.learn(cx);
        cx.notify()
    }
}

/// what the camera wrote down
fn facts(p: &Path) -> Vec<(&'static str, String)> {
    const KEYS: [(&str, &str); 6] = [
        ("Exif.Photo.DateTimeOriginal", "taken"),
        ("Exif.Image.Model", "camera"),
        ("Exif.Photo.LensModel", "lens"),
        ("Exif.Photo.ExposureTime", "exposure"),
        ("Exif.Photo.FNumber", "aperture"),
        ("Exif.Photo.ISOSpeedRatings", "iso"),
    ];
    let mut c = Command::new("exiv2");
    c.args(["-q", "-Pkt"]);
    for (k, _) in KEYS {
        c.args(["-g", k]);
    }
    let t = thumbs::output(c.arg(p), 6)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    KEYS.iter()
        .filter_map(|(k, n)| {
            let v = t
                .lines()
                .find_map(|l| l.strip_prefix(k).filter(|r| r.starts_with(' ')))?
                .trim();
            (!v.is_empty()).then(|| (*n, v.to_string()))
        })
        .collect()
}
