//! what the window knows and does; how it is drawn is in view.rs
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use coral::menu::{Menu, MenuItem, Menus};
use coral::model::{self, Entry, Kind, SortBy};
use coral::theme::Theme;
use coral::{off, store, thumbs};
use gpui::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::bus::{self, Msg, Told};
use crate::mpv::{Event, Mpv};

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Memory {
    pub size: Option<(f32, f32)>,
    pub volume: f64,
    pub repeat: u8,
    pub list: bool,
    /// languages of the subtitles, the best first (`en,eng`); empty: the one of the system
    pub subtitles: String,
}
impl Default for Memory {
    fn default() -> Self {
        Memory {
            size: None,
            volume: 80.,
            repeat: 0,
            list: true,
            subtitles: String::new(),
        }
    }
}

pub fn memory_file() -> PathBuf {
    store::state_dir("siren").join("memory.json")
}

#[derive(Clone, Debug)]
pub struct Track {
    pub id: i64,
    pub kind: String,
    pub on: bool,
    pub name: String,
}
#[derive(Clone, Default, Debug)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub secs: f64,
}
pub struct Toast {
    pub id: u64,
    pub text: String,
    pub icon: &'static str,
    pub bad: bool,
    pub gone: bool,
}
/// a little picture of the place under the pointer
#[derive(Default)]
pub struct Peek {
    pub at: Option<f32>,
    asked: Option<u32>,
    pub made: HashMap<u32, Option<Arc<RenderImage>>>,
}

pub const PARTS: f32 = 150.;

pub struct Player {
    pub focus: FocusHandle,
    pub mpv: Option<Mpv>,
    pub frame: Option<Arc<RenderImage>>,
    pub time: f64,
    pub secs: f64,
    pub paused: bool,
    pub mute: bool,
    pub volume: f64,
    pub speed: f64,
    pub ended: bool,
    pub waits: bool,
    pub seekable: bool,
    pub path: Option<String>,
    media: String,
    tags: HashMap<String, String>,
    pub tracks: Vec<Track>,
    pub chapters: Vec<(f64, String)>,
    pub shape: (f32, f32),
    fitted: bool,
    covered: bool,
    pub queue: Vec<String>,
    pub pos: Option<usize>,
    pub shuffle: bool,
    pub songs: HashMap<String, Song>,
    /// the file whose picture is the cover, and the colour of it
    pub cover: Option<Entry>,
    pub tint: Option<Hsla>,
    inked: bool,
    pub waves: Option<(String, Arc<Vec<f32>>)>,
    pub peek: Peek,
    pub stage: Rc<Cell<Bounds<Pixels>>>,
    pub line: Rc<Cell<Bounds<Pixels>>>,
    pub loud: Rc<Cell<Bounds<Pixels>>>,
    pub seeking: Option<f32>,
    sought: Instant,
    pub loudly: bool,
    pressed: Option<Point<Pixels>>,
    pub shown: bool,
    moved: Instant,
    pub over: bool,
    pub menu: Option<Menu<Player>>,
    pub toast: Option<Toast>,
    pub scroll: UniformListScrollHandle,
    pub mem: Memory,
    say: Option<async_channel::Sender<Told>>,
    told: Told,
    jumps: u64,
    next: u64,
    turn: u64,
    _tasks: Vec<Task<()>>,
    _subs: Vec<Subscription>,
}

impl Menus for Player {
    fn menu(&mut self) -> &mut Option<Menu<Player>> {
        &mut self.menu
    }
}

pub fn plays(name: &str) -> Option<bool> {
    match Kind::of(name, 0) {
        Kind::Video => Some(true),
        Kind::Audio => Some(false),
        _ => None,
    }
}
fn words(name: &str) -> bool {
    matches!(
        model::ext(name).as_str(),
        "srt" | "ass" | "ssa" | "vtt" | "sub"
    )
}
pub fn clock(s: f64) -> String {
    let s = s.max(0.) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}
pub fn stem(p: &str) -> String {
    let n = p.trim_end_matches('/').rsplit('/').next().unwrap_or(p);
    if p.contains("://") {
        n.into()
    } else {
        model::split_name(n).0.into()
    }
}

/// a file brings its neighbours of the same kind along, a folder all that it holds
fn gather(what: Vec<String>) -> (Vec<String>, usize) {
    let near = |d: &Path, video: Option<bool>| -> Vec<String> {
        let mut v = model::list(d).unwrap_or_default();
        model::sort(&mut v, SortBy::Name, false, false);
        v.iter()
            .filter(|e| !e.dir && !e.broken && !e.hidden)
            .filter(|e| plays(&e.name).is_some_and(|k| video.is_none_or(|v| v == k)))
            .map(|e| e.path.display().to_string())
            .collect()
    };
    let what: Vec<String> = what
        .into_iter()
        .map(|w| {
            model::from_uri(&w)
                .map(|p| p.display().to_string())
                .unwrap_or(w)
        })
        .collect();
    if let [one] = &what[..]
        && !one.contains("://")
        && !Path::new(one).is_dir()
    {
        let p = Path::new(one);
        let v = p.parent().map(|d| near(d, plays(one))).unwrap_or_default();
        return match v.iter().position(|x| x == one) {
            Some(i) => (v, i),
            None => (what, 0),
        };
    }
    (
        what.into_iter()
            .flat_map(|w| {
                if !w.contains("://") && Path::new(&w).is_dir() {
                    near(Path::new(&w), None)
                } else {
                    vec![w]
                }
            })
            .collect(),
        0,
    )
}

/// subtitles in the language of the system first, then in english
pub fn subtitles(lang: &str) -> String {
    let l: String = lang
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    if matches!(l.as_str(), "" | "C" | "POSIX" | "en") {
        "en,eng".into()
    } else {
        format!("{l},en,eng")
    }
}

fn options(languages: &str) -> Vec<(&'static str, String)> {
    let font = coral::theme::ui_font().to_string();
    let seen = store::state_dir("siren").join("seen");
    std::fs::create_dir_all(&seen).ok();
    let mut v: Vec<(&str, String)> = [
        ("config", "no"),
        ("terminal", "no"),
        ("vo", "libmpv"),
        ("idle", "yes"),
        ("keep-open", "yes"),
        ("hwdec", "auto-copy-safe"),
        ("audio-display", "no"),
        ("osd-level", "0"),
        ("keepaspect", "no"),
        ("input-default-bindings", "no"),
        ("ytdl", "yes"),
        ("ytdl-format", "bestvideo[height<=?1440]+bestaudio/best"),
        ("slang", languages),
        ("sub-auto", "fuzzy"),
        ("sub-font", font.as_str()),
        ("volume-max", "130"),
        ("audio-client-name", "siren"),
        ("watch-later-options", "start"),
        ("screenshot-template", "%F-%P"),
    ]
    .map(|(k, v)| (k, v.to_string()))
    .into();
    v.push(("watch-later-dir", seen.display().to_string()));
    v.push((
        "screenshot-directory",
        store::user_dir("PICTURES")
            .unwrap_or_else(model::home)
            .join("Screenshots")
            .display()
            .to_string(),
    ));
    if cfg!(test) {
        v.push(("ao", "null".into()))
    }
    v
}

impl Player {
    pub fn new(
        what: Vec<String>,
        mem: Memory,
        say: Option<async_channel::Sender<Told>>,
        hear: Option<async_channel::Receiver<Msg>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Player {
        let lang = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|k| std::env::var(k).ok())
            .find(|v| !v.is_empty())
            .unwrap_or_default();
        let o = options(&if mem.subtitles.is_empty() {
            subtitles(&lang)
        } else {
            mem.subtitles.clone()
        });
        let made = Mpv::new(&o.iter().map(|(k, v)| (*k, v.as_str())).collect::<Vec<_>>());
        let mut s = Player {
            focus: cx.focus_handle(),
            mpv: None,
            frame: None,
            time: 0.,
            secs: 0.,
            paused: false,
            mute: false,
            volume: mem.volume,
            speed: 1.,
            ended: false,
            waits: false,
            seekable: false,
            path: None,
            media: String::new(),
            tags: HashMap::new(),
            tracks: vec![],
            chapters: vec![],
            shape: (0., 0.),
            fitted: false,
            covered: false,
            queue: vec![],
            pos: None,
            shuffle: false,
            songs: HashMap::new(),
            cover: None,
            tint: None,
            inked: false,
            waves: None,
            peek: Peek::default(),
            stage: Default::default(),
            line: Default::default(),
            loud: Default::default(),
            seeking: None,
            sought: Instant::now(),
            loudly: false,
            pressed: None,
            shown: true,
            moved: Instant::now(),
            over: false,
            menu: None,
            toast: None,
            scroll: UniformListScrollHandle::new(),
            mem,
            say,
            told: Told::default(),
            jumps: 0,
            next: 0,
            turn: 0,
            _tasks: vec![],
            _subs: vec![
                cx.observe_global::<Theme>(|_, cx| cx.notify()),
                coral::theme::follow(window, cx),
            ],
        };
        match made {
            Ok(m) => {
                let (frames, events) = (m.frames.clone(), m.events.clone());
                s._tasks.push(cx.spawn(async move |this, cx| {
                    while let Ok(f) = frames.recv().await {
                        if this
                            .update(cx, |s, cx| {
                                if let Some(o) = s.frame.replace(f) {
                                    cx.drop_image(o, None)
                                }
                                cx.notify()
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                }));
                s._tasks.push(cx.spawn_in(window, async move |this, cx| {
                    while let Ok(e) = events.recv().await {
                        let mut v = vec![e];
                        while let Ok(e) = events.try_recv() {
                            v.push(e)
                        }
                        if this
                            .update_in(cx, |s, w, cx| {
                                for e in v {
                                    s.hear(e, w, cx)
                                }
                                s.tell()
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                }));
                m.set("volume", &format!("{}", s.mem.volume));
                s.mpv = Some(m);
                s.repeat(s.mem.repeat, cx);
            }
            Err(e) => s.say(format!("mpv: {e}"), "alert-triangle", true, cx),
        }
        if let Some(rx) = hear {
            s._tasks.push(cx.spawn_in(window, async move |this, cx| {
                while let Ok(m) = rx.recv().await {
                    if this.update_in(cx, |s, w, cx| s.asked(m, w, cx)).is_err() {
                        break;
                    }
                }
            }))
        }
        // the pointer and the buttons go away over a film
        s._tasks.push(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(300))
                    .await;
                if this.update_in(cx, |s, w, cx| s.quiet(w, cx)).is_err() {
                    break;
                }
            }
        }));
        window.focus(&s.focus, cx);
        if !what.is_empty() {
            s.open(what, cx)
        }
        s
    }

    pub fn m(&self, a: &[&str]) {
        if let Some(m) = &self.mpv {
            m.run(a)
        }
    }
    pub fn set(&self, k: &str, v: &str) {
        if let Some(m) = &self.mpv {
            m.set(k, v)
        }
    }
    pub fn film(&self) -> bool {
        self.tracks.iter().any(|t| t.kind == "video" && t.on)
    }
    pub fn there(&self) -> bool {
        self.path.is_some()
    }
    pub fn remember(&mut self, f: impl FnOnce(&mut Memory)) {
        f(&mut self.mem);
        if !cfg!(test) {
            store::write(&memory_file(), &self.mem)
        }
    }

    pub fn title(&self) -> String {
        let p = self.path.clone().unwrap_or_default();
        self.tags
            .get("title")
            .cloned()
            .or_else(|| {
                Some(self.media.clone()).filter(|m| !m.is_empty() && !p.ends_with(m.as_str()))
            })
            .unwrap_or_else(|| stem(&p))
    }
    pub fn artist(&self) -> String {
        self.tags
            .get("artist")
            .or(self.tags.get("album_artist"))
            .cloned()
            .unwrap_or_default()
    }
    pub fn album(&self) -> String {
        self.tags.get("album").cloned().unwrap_or_default()
    }

    // ─── what mpv says ───

    fn hear(&mut self, e: Event, window: &mut Window, cx: &mut Context<Self>) {
        let (name, v) = match e {
            Event::Is(n, v) => (n, v),
            Event::Loaded => {
                self.arrived(cx);
                return;
            }
            Event::Failed(e) => {
                let n = self.path.as_deref().map(stem).unwrap_or_default();
                self.say(format!("{n}: {e}"), "alert-triangle", true, cx);
                return;
            }
            Event::Jumped => {
                self.jumps += 1;
                cx.notify();
                return;
            }
        };
        let yes = v.as_deref() == Some("yes");
        let num = || v.as_deref().and_then(|v| v.parse::<f64>().ok());
        let json = || {
            v.as_deref()
                .and_then(|v| serde_json::from_str::<Value>(v).ok())
                .unwrap_or(Value::Null)
        };
        let text = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
        match name {
            "time-pos" => {
                let old = self.time;
                self.time = num().unwrap_or(0.);
                bus::NOW.store((self.time * 1e6) as i64, Relaxed);
                // music needs no more than some steps in a second
                if (old * 5.) as i64 == (self.time * 5.) as i64 {
                    return;
                }
            }
            "duration" => self.secs = num().unwrap_or(0.),
            "pause" => self.paused = yes,
            "mute" => self.mute = yes,
            "volume" => self.volume = num().unwrap_or(self.volume),
            "speed" => self.speed = num().unwrap_or(1.),
            "eof-reached" => self.ended = yes,
            "paused-for-cache" => self.waits = yes,
            "seekable" => self.seekable = yes,
            "dwidth" => {
                self.shape.0 = num().unwrap_or(0.) as f32;
                self.fit(window)
            }
            "dheight" => {
                self.shape.1 = num().unwrap_or(0.) as f32;
                self.fit(window)
            }
            "path" => {
                self.path = v.map(|p| p.to_string());
                self.fresh(cx)
            }
            "media-title" => self.media = v.unwrap_or_default(),
            "metadata" => {
                self.tags = json()
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter_map(|(k, v)| {
                        Some((
                            k.to_lowercase(),
                            v.as_str().filter(|s| !s.trim().is_empty())?.to_string(),
                        ))
                    })
                    .collect()
            }
            "track-list" => {
                let v = json();
                let all = v.as_array().cloned().unwrap_or_default();
                let art = |t: &Value| {
                    t["albumart"].as_bool() == Some(true) || t["image"].as_bool() == Some(true)
                };
                self.covered = all.iter().any(art);
                self.tracks = all
                    .iter()
                    .filter(|t| !art(t))
                    .map(|t| Track {
                        id: t["id"].as_i64().unwrap_or(0),
                        kind: text(t, "type"),
                        on: t["selected"].as_bool() == Some(true),
                        name: [
                            text(t, "title"),
                            text(t, "lang"),
                            if text(t, "title").is_empty() {
                                text(t, "codec")
                            } else {
                                String::new()
                            },
                        ]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join("  ·  "),
                    })
                    .collect();
                if !self.film()
                    && let Some(f) = self.frame.take()
                {
                    cx.drop_image(f, None)
                }
            }
            "chapter-list" => {
                self.chapters = json()
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|c| (c["time"].as_f64().unwrap_or(0.), text(c, "title")))
                    .collect()
            }
            "playlist" => {
                let q: Vec<String> = json()
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|i| text(i, "filename"))
                    .collect();
                if q != self.queue {
                    self.queue = q;
                    self.know(cx)
                }
            }
            "playlist-pos" => {
                let p = num().filter(|p| *p >= 0.).map(|p| p as usize);
                if p != self.pos {
                    self.pos = p;
                    if let Some(p) = p {
                        self.scroll.scroll_to_item(p, ScrollStrategy::Center)
                    }
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// another file: nothing of the last one stays
    fn fresh(&mut self, cx: &mut Context<Self>) {
        self.turn += 1;
        (
            self.time,
            self.secs,
            self.cover,
            self.tint,
            self.inked,
            self.waves,
            self.covered,
        ) = (0., 0., None, None, false, None, false);
        self.tags.clear();
        self.chapters.clear();
        for i in std::mem::take(&mut self.peek).made.into_values().flatten() {
            cx.drop_image(i, None)
        }
    }

    fn arrived(&mut self, cx: &mut Context<Self>) {
        self.jumps += 1;
        cx.notify();
        let Some(p) = self.path.clone().filter(|p| !p.contains("://")) else {
            return;
        };
        if self.film() {
            return;
        }
        let (own, turn) = (self.covered, self.turn);
        cx.spawn(async move |this, cx| {
            let q = p.clone();
            let c = off(move || {
                let p = Path::new(&q);
                if own {
                    return Entry::read(p);
                }
                // a picture beside the songs
                let mut v = model::list(p.parent()?).ok()?;
                v.retain(|e| e.kind == Kind::Image);
                let rank = |n: &str| {
                    ["cover", "folder", "front", "album"]
                        .iter()
                        .position(|w| model::split_name(n).0.eq_ignore_ascii_case(w))
                };
                v.iter()
                    .filter_map(|e| Some((rank(&e.name)?, e)))
                    .min_by_key(|x| x.0)
                    .map(|x| (**x.1).clone())
            })
            .await;
            if !this
                .update(cx, |s, cx| {
                    if s.turn == turn {
                        s.cover = c;
                        cx.notify()
                    }
                    s.turn == turn
                })
                .unwrap_or(false)
            {
                return;
            }
            let q = p.clone();
            let w = off(move || waves(&q)).await;
            this.update(cx, |s, cx| {
                if s.turn == turn
                    && let Some(w) = w
                {
                    s.waves = Some((p, Arc::new(w)));
                    cx.notify()
                }
            })
            .ok();
        })
        .detach();
    }

    /// the colour of the cover, once it is there; the shell gets the picture too
    pub fn ink(&mut self, i: &RenderImage) {
        if self.inked {
            return;
        }
        self.inked = true;
        self.tint = i.as_bytes(0).and_then(colour);
        self.tell();
    }

    /// names and lengths of the songs in the list
    fn know(&mut self, cx: &mut Context<Self>) {
        let v: Vec<String> = self
            .queue
            .iter()
            .filter(|p| {
                !p.contains("://") && plays(p) == Some(false) && !self.songs.contains_key(*p)
            })
            .take(600)
            .cloned()
            .collect();
        if v.is_empty() {
            return;
        }
        for p in &v {
            self.songs.insert(
                p.clone(),
                Song {
                    title: stem(p),
                    ..Song::default()
                },
            );
        }
        let (tx, rx) = async_channel::unbounded();
        std::thread::spawn(move || {
            for p in v {
                if let Some(s) = song(&p)
                    && tx.send_blocking((p, s)).is_err()
                {
                    return;
                }
            }
        });
        cx.spawn(async move |this, cx| {
            while let Ok(x) = rx.recv().await {
                let mut v = vec![x];
                while let Ok(x) = rx.try_recv() {
                    v.push(x)
                }
                if this
                    .update(cx, |s, cx| {
                        s.songs.extend(v);
                        cx.notify()
                    })
                    .is_err()
                {
                    return;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
            }
        })
        .detach();
    }

    /// the window takes the shape of the first film
    fn fit(&mut self, window: &mut Window) {
        let (w, h) = self.shape;
        if self.fitted || w < 2. || h < 2. || !self.film() || window.is_fullscreen() {
            return;
        }
        self.fitted = true;
        let now = window.viewport_size();
        let area = (f32::from(now.width) * f32::from(now.height)).max(500_000.);
        let ww = (area * w / h).sqrt().clamp(480., 1400.);
        window.resize(size(
            px(ww.round()),
            px((ww * h / w).clamp(300., 900.).round()),
        ));
    }

    // ─── what the others hear and ask ───

    pub fn tell(&mut self) {
        let art = match &self.cover {
            Some(e) if e.kind == Kind::Audio => Some(thumbs::cached(&e.path, 512))
                .filter(|p| p.exists())
                .map(|p| model::uri(&p)),
            Some(e) => Some(model::uri(&e.path)),
            None => None,
        }
        .unwrap_or_default();
        let playing = self.there() && !self.paused && !self.ended;
        let t = Told {
            there: self.there(),
            playing,
            title: if self.there() {
                self.title()
            } else {
                String::new()
            },
            artist: self.artist(),
            album: self.album(),
            art,
            url: self
                .path
                .as_ref()
                .map(|p| {
                    if p.contains("://") {
                        p.clone()
                    } else {
                        model::uri(Path::new(p))
                    }
                })
                .unwrap_or_default(),
            secs: self.secs,
            volume: self.volume / 100.,
            rate: self.speed,
            repeat: self.mem.repeat,
            shuffle: self.shuffle,
            next: self.has_next(),
            prev: self.there(),
            seekable: self.seekable,
            awake: playing && self.film(),
            jumps: self.jumps,
        };
        if t != self.told {
            self.told = t.clone();
            if let Some(s) = &self.say {
                s.try_send(t).ok();
            }
        }
    }

    fn asked(&mut self, m: Msg, window: &mut Window, cx: &mut Context<Self>) {
        match m {
            Msg::Open(v) => {
                self.open(v, cx);
                window.activate_window()
            }
            Msg::Raise => window.activate_window(),
            Msg::Quit => self.close(window),
            Msg::Play(on) => {
                if on == self.paused || on && self.ended {
                    self.toggle(cx)
                }
            }
            Msg::Toggle => self.toggle(cx),
            Msg::Stop => {
                self.keep();
                self.m(&["stop"])
            }
            Msg::Next => self.step(1, cx),
            Msg::Prev => self.step(-1, cx),
            Msg::By(d) => self.by(d, cx),
            Msg::To(t) => self.to(t, true),
            Msg::Repeat(n) => self.repeat(n, cx),
            Msg::Shuffle(on) => {
                if on != self.shuffle {
                    self.mix(cx)
                }
            }
            Msg::Rate(r) => self.pace(r, cx),
            Msg::Volume(v) => self.louder(v * 100., cx),
        }
        self.tell();
    }

    // ─── playing ───

    /// a long film goes on from here the next time
    pub fn keep(&self) {
        if self.film()
            && self.secs > 300.
            && self.time > 20.
            && self.time < self.secs - 60.
            && let Some(m) = &self.mpv
        {
            m.run_now(&["write-watch-later-config"])
        }
    }

    pub fn open(&mut self, what: Vec<String>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let (v, at) = off(move || gather(what)).await;
            this.update(cx, |s, cx| {
                if v.is_empty() {
                    s.say("there is nothing to play", "music", false, cx);
                    return;
                }
                s.keep();
                s.shuffle = false;
                let Some(m) = &s.mpv else { return };
                m.run(&["stop"]);
                for p in &v {
                    m.run(&["loadfile", p, "append"])
                }
                m.run(&["playlist-play-index", &at.to_string()]);
                m.set("pause", "no");
            })
            .ok();
        })
        .detach();
    }

    /// let go over the window: subtitles to the film, the rest to the end of the list
    pub fn add(&mut self, v: Vec<String>, cx: &mut Context<Self>) {
        let (subs, v): (Vec<_>, Vec<_>) = v.into_iter().partition(|p| words(p));
        for p in &subs {
            if self.film() {
                self.m(&["sub-add", p]);
                self.say("subtitles are there", "badge-cc", false, cx)
            }
        }
        if v.is_empty() {
            return;
        }
        if !self.there() || self.queue.is_empty() {
            self.open(v, cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            let v = off(move || {
                v.into_iter()
                    .flat_map(|w| {
                        if Path::new(&w).is_dir() {
                            gather(vec![w]).0
                        } else if plays(&w).is_some() || w.contains("://") {
                            vec![w]
                        } else {
                            vec![]
                        }
                    })
                    .collect::<Vec<_>>()
            })
            .await;
            this.update(cx, |s, cx| {
                for p in &v {
                    s.m(&["loadfile", p, "append"])
                }
                s.say(
                    format!("{} in the list", model::plural(v.len(), "more file")),
                    "playlist",
                    false,
                    cx,
                )
            })
            .ok();
        })
        .detach();
    }

    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        if !self.there() {
            return;
        }
        if self.ended {
            self.m(&["seek", "0", "absolute"]);
            self.set("pause", "no")
        } else {
            self.m(&["cycle", "pause"])
        }
        self.wake(cx);
    }

    pub fn to(&self, t: f64, exact: bool) {
        self.m(&[
            "seek",
            &format!("{:.3}", t.clamp(0., (self.secs - 0.1).max(0.))),
            if exact {
                "absolute+exact"
            } else {
                "absolute+keyframes"
            },
        ])
    }
    pub fn by(&mut self, d: f64, cx: &mut Context<Self>) {
        if self.there() {
            self.m(&["seek", &format!("{d}"), "relative+exact"]);
            self.wake(cx)
        }
    }

    pub fn has_next(&self) -> bool {
        self.pos.is_some_and(|p| p + 1 < self.queue.len())
            || self.mem.repeat == 1 && self.queue.len() > 1
    }

    pub fn step(&mut self, by: i32, cx: &mut Context<Self>) {
        // back means to the beginning first, as in every player
        if by < 0 && (self.time > 4. || self.pos == Some(0) && self.mem.repeat != 1) {
            self.to(0., true);
            return;
        }
        if by > 0 && !self.has_next() {
            return;
        }
        self.keep();
        self.m(&[if by > 0 {
            "playlist-next"
        } else {
            "playlist-prev"
        }]);
        self.set("pause", "no");
        self.wake(cx);
    }
    pub fn jump(&mut self, i: usize, cx: &mut Context<Self>) {
        if Some(i) == self.pos {
            self.toggle(cx)
        } else {
            self.keep();
            self.m(&["playlist-play-index", &i.to_string()]);
            self.set("pause", "no")
        }
    }

    pub fn repeat(&mut self, n: u8, cx: &mut Context<Self>) {
        let n = n % 3;
        self.remember(|m| m.repeat = n);
        self.set("loop-playlist", if n == 1 { "inf" } else { "no" });
        self.set("loop-file", if n == 2 { "inf" } else { "no" });
        self.tell();
        cx.notify();
    }
    pub fn mix(&mut self, cx: &mut Context<Self>) {
        self.shuffle = !self.shuffle;
        self.m(&[if self.shuffle {
            "playlist-shuffle"
        } else {
            "playlist-unshuffle"
        }]);
        self.tell();
        cx.notify()
    }

    pub fn louder(&mut self, v: f64, cx: &mut Context<Self>) {
        self.volume = v.clamp(0., 130.).round();
        self.set("volume", &format!("{}", self.volume));
        if self.mute && v > 0. {
            self.set("mute", "no")
        }
        self.mem.volume = self.volume;
        cx.notify();
    }
    /// by the wheel or a key: it says how loud it is now
    pub fn turn_up(&mut self, d: f64, cx: &mut Context<Self>) {
        self.louder(self.volume + d, cx);
        self.say(
            format!("{:.0} %", self.volume),
            if self.volume < 1. {
                "volume-off"
            } else {
                "volume"
            },
            false,
            cx,
        )
    }
    pub fn pace(&mut self, r: f64, cx: &mut Context<Self>) {
        let r = (r.clamp(0.25, 4.) * 100.).round() / 100.;
        self.set("speed", &format!("{r}"));
        self.say(format!("× {r}"), "gauge", false, cx)
    }

    pub fn next_words(&mut self, cx: &mut Context<Self>) {
        let v: Vec<Track> = self
            .tracks
            .iter()
            .filter(|t| t.kind == "sub")
            .cloned()
            .collect();
        if v.is_empty() {
            self.say("no subtitles here", "badge-cc", false, cx);
            return;
        }
        let to = match v.iter().position(|t| t.on) {
            None => v.first(),
            Some(i) => v.get(i + 1),
        };
        self.set("sid", &to.map_or("no".into(), |t| t.id.to_string()));
        self.say(
            to.map_or("subtitles are off".into(), |t| t.name.clone()),
            "badge-cc",
            false,
            cx,
        );
    }

    pub fn snap(&mut self, cx: &mut Context<Self>) {
        if self.film() {
            self.m(&["screenshot", "subtitles"]);
            self.say("the frame is in the screenshots", "camera", false, cx)
        }
    }

    // ─── the hand ───

    /// a part of the line, 0 to 1
    pub fn part(&self, x: Pixels) -> f32 {
        let b = self.line.get();
        (f32::from(x - b.origin.x) / f32::from(b.size.width).max(1.)).clamp(0., 1.)
    }
    pub fn volume_at(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let b = self.loud.get();
        let v = f32::from(x - b.origin.x) / f32::from(b.size.width).max(1.);
        self.louder(v.clamp(0., 1.) as f64 * 100., cx)
    }

    pub fn down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.pressed = Some(e.position);
        // the first press of the two has stopped it: it goes on, large
        if e.click_count == 2 && self.film() {
            self.pressed = None;
            self.toggle(cx);
            window.toggle_fullscreen()
        }
    }

    pub fn moved(&mut self, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.wake(cx);
        if e.pressed_button != Some(MouseButton::Left) {
            self.up(false, cx);
            return;
        }
        if self.seeking.is_some() {
            let k = self.part(e.position.x);
            self.seeking = Some(k);
            if self.sought.elapsed() > Duration::from_millis(90) {
                self.sought = Instant::now();
                self.to(k as f64 * self.secs, false)
            }
            cx.notify();
        } else if self.loudly {
            self.volume_at(e.position.x, cx)
        } else if self
            .pressed
            .is_some_and(|p| (e.position - p).magnitude() > 6.)
        {
            self.pressed = None;
            if !window.is_fullscreen() && !cfg!(test) {
                window.start_window_move()
            }
        }
    }

    pub fn up(&mut self, here: bool, cx: &mut Context<Self>) {
        if let Some(k) = self.seeking.take() {
            self.time = k as f64 * self.secs;
            self.to(self.time, true);
            cx.notify()
        }
        if std::mem::take(&mut self.loudly) {
            self.remember(|_| {});
            cx.notify()
        }
        if self.pressed.take().is_some() && here && self.film() {
            self.toggle(cx)
        }
    }

    pub fn wake(&mut self, cx: &mut Context<Self>) {
        self.moved = Instant::now();
        if !self.shown {
            self.shown = true;
            cx.notify()
        }
    }

    fn quiet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hide = self.film()
            && !self.paused
            && !self.ended
            && self.menu.is_none()
            && self.seeking.is_none()
            && !self.loudly
            && self.peek.at.is_none()
            && !self.over
            && self.moved.elapsed() > Duration::from_millis(2200);
        if !hide || !self.shown {
            return;
        }
        self.shown = false;
        cx.notify();
        // gpui hides the pointer only when somebody types: so somebody does, a letter that means nothing
        if window.is_window_hovered() && !cfg!(test) {
            cx.set_cursor_hide_mode(CursorHideMode::OnTyping);
            window.defer(cx, |w, cx| {
                w.dispatch_keystroke(
                    Keystroke {
                        modifiers: Modifiers::default(),
                        key: "nothing".into(),
                        key_char: Some("\u{200b}".into()),
                    },
                    cx,
                );
                cx.set_cursor_hide_mode(CursorHideMode::Never)
            });
        }
    }

    /// a look at another place of the film
    pub fn look(&mut self, k: Option<f32>, cx: &mut Context<Self>) {
        self.peek.at = k;
        cx.notify();
        let (Some(k), true, Some(p)) = (
            k,
            self.film() && self.secs > 5.,
            self.path.clone().filter(|p| !p.contains("://")),
        ) else {
            return;
        };
        let n = (k * PARTS) as u32;
        if self.peek.made.contains_key(&n) || self.peek.asked == Some(n) {
            return;
        }
        self.peek.asked = Some(n);
        let (at, turn) = (n as f64 / PARTS as f64 * self.secs, self.turn);
        cx.spawn(async move |this, cx| {
            // not for every place that the pointer runs over
            cx.background_executor()
                .timer(Duration::from_millis(70))
                .await;
            if !this
                .read_with(cx, |s, _| s.peek.asked == Some(n) && s.turn == turn)
                .unwrap_or(false)
            {
                return;
            }
            let i = off(move || {
                thumbs::output(
                    Command::new("ffmpeg")
                        .args(["-v", "error", "-ss", &format!("{at:.2}"), "-i"])
                        .arg(&p)
                        .args([
                            "-an",
                            "-sn",
                            "-frames:v",
                            "1",
                            "-vf",
                            "scale=320:-2",
                            "-f",
                            "image2pipe",
                            "-c:v",
                            "png",
                            "-",
                        ]),
                    6,
                )
                .and_then(|b| image::load_from_memory(&b).ok())
                .map(|i| Arc::new(thumbs::render(i)))
            })
            .await;
            this.update(cx, |s, cx| {
                if s.turn == turn {
                    s.peek.made.insert(n, i);
                    if s.peek.asked == Some(n) {
                        s.peek.asked = None
                    }
                    cx.notify()
                }
            })
            .ok();
        })
        .detach();
    }

    // ─── menus and keys ───

    fn choices(&self, kind: &'static str, key: &'static str, off: bool) -> Vec<MenuItem<Self>> {
        let v: Vec<&Track> = self.tracks.iter().filter(|t| t.kind == kind).collect();
        let mut m: Vec<MenuItem<Self>> = v
            .iter()
            .map(|t| {
                let id = t.id.to_string();
                MenuItem::check(
                    if t.name.is_empty() {
                        format!("track {}", t.id)
                    } else {
                        t.name.clone()
                    },
                    "circle",
                    t.on,
                    move |s: &mut Self, _, _| s.set(key, &id),
                )
            })
            .collect();
        if off && !m.is_empty() {
            m.insert(
                0,
                MenuItem::check(
                    "off",
                    "x",
                    !v.iter().any(|t| t.on),
                    move |s: &mut Self, _, _| s.set(key, "no"),
                ),
            )
        }
        m
    }

    pub fn more(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let mut m: Vec<MenuItem<Self>> = vec![];
        let (sound, subs) = (
            self.choices("audio", "aid", false),
            self.choices("sub", "sid", true),
        );
        if !subs.is_empty() {
            m.push(MenuItem::More {
                title: "subtitles".into(),
                icon: "badge-cc",
                items: subs,
            })
        }
        if sound.len() > 1 {
            m.push(MenuItem::More {
                title: "sound".into(),
                icon: "volume",
                items: sound,
            })
        }
        if !self.chapters.is_empty() {
            m.push(MenuItem::More {
                title: "chapters".into(),
                icon: "list",
                items: self
                    .chapters
                    .iter()
                    .take(40)
                    .map(|(t, n)| {
                        let t = *t;
                        MenuItem::act(
                            if n.is_empty() { clock(t) } else { n.clone() },
                            "player-play",
                            &clock(t),
                            move |s: &mut Self, _, _| s.to(t, true),
                        )
                    })
                    .collect(),
            })
        }
        let now = self.speed;
        m.push(MenuItem::More {
            title: "speed".into(),
            icon: "gauge",
            items: [0.5, 0.75, 1., 1.25, 1.5, 1.75, 2.]
                .into_iter()
                .map(|r| {
                    MenuItem::check(
                        format!("× {r}"),
                        "gauge",
                        (now - r).abs() < 0.01,
                        move |s: &mut Self, _, cx| s.pace(r, cx),
                    )
                })
                .collect(),
        });
        if self.film() {
            m.push(MenuItem::act(
                "keep this frame",
                "camera",
                "s",
                |s: &mut Self, _, cx| s.snap(cx),
            ))
        }
        m.push(MenuItem::Line);
        m.push(MenuItem::check(
            "list",
            "playlist",
            self.mem.list,
            |s: &mut Self, _, cx| s.toggle_list(cx),
        ));
        m.push(MenuItem::act(
            "whole screen",
            "maximize",
            "f",
            |_: &mut Self, w, _| w.toggle_fullscreen(),
        ));
        if self.path.as_ref().is_some_and(|p| !p.contains("://")) {
            m.push(MenuItem::act(
                "show in its folder",
                "folder-open",
                "",
                |s: &mut Self, _, cx| {
                    if let Some(p) = &s.path {
                        match coral::desktop::show(Path::new(p)) {
                            Ok(()) => {}
                            Err(e) => s.say(e, "alert-triangle", true, cx),
                        }
                    }
                },
            ))
        }
        self.next += 1;
        self.menu = Some(Menu::new(at, m, self.next));
        cx.notify();
    }

    pub fn toggle_list(&mut self, cx: &mut Context<Self>) {
        self.remember(|m| m.list = !m.list);
        cx.notify()
    }

    pub fn say(
        &mut self,
        text: impl Into<String>,
        icon: &'static str,
        bad: bool,
        cx: &mut Context<Self>,
    ) {
        self.next += 1;
        // the same place, new words: it does not jump
        let id = match &self.toast {
            Some(t) if !t.gone => t.id,
            _ => self.next,
        };
        self.toast = Some(Toast {
            id,
            text: text.into(),
            icon,
            bad,
            gone: false,
        });
        self.turn_of_words(cx, if bad { 6000 } else { 1500 });
    }
    fn turn_of_words(&mut self, cx: &mut Context<Self>, ms: u64) {
        let n = self.next;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(ms))
                .await;
            this.update(cx, |s, cx| {
                if s.next == n
                    && let Some(t) = &mut s.toast
                {
                    t.gone = true;
                    cx.notify()
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn bye(&mut self, window: &mut Window) {
        self.keep();
        if !window.is_fullscreen() {
            let s = window.viewport_size();
            let s = (f32::from(s.width), f32::from(s.height));
            self.remember(|m| m.size = Some(s))
        }
    }
    pub fn close(&mut self, window: &mut Window) {
        self.bye(window);
        window.remove_window()
    }

    pub fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (m, k) = (e.keystroke.modifiers, e.keystroke.key.as_str());
        cx.stop_propagation();
        if k == "nothing" {
            return;
        }
        if self.menu.is_some() {
            coral::menu::key(self, k, window, cx);
            return;
        }
        if m.alt || m.platform {
            return;
        }
        match (m.control, k) {
            (true, "w" | "q") | (_, "q") => self.close(window),
            (true, "v") => {
                if let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    let t = t.trim().to_string();
                    if t.contains("://") || Path::new(&t).exists() {
                        self.open(vec![t], cx)
                    } else {
                        self.say("this is not an address", "link", false, cx)
                    }
                }
            }
            (true, "right") | (_, "n" | "pagedown") => self.step(1, cx),
            (true, "left") | (_, "p" | "pageup") => self.step(-1, cx),
            (true, _) => {}
            (_, "space" | "k") => self.toggle(cx),
            (_, "right") => self.by(if m.shift { 60. } else { 5. }, cx),
            (_, "left") => self.by(if m.shift { -60. } else { -5. }, cx),
            (_, "up") => self.turn_up(5., cx),
            (_, "down") => self.turn_up(-5., cx),
            (_, "home") => self.to(0., true),
            (_, "m") => {
                self.m(&["cycle", "mute"]);
                self.say(
                    if self.mute { "sound is back" } else { "silent" },
                    if self.mute { "volume" } else { "volume-off" },
                    false,
                    cx,
                )
            }
            (_, "f" | "f11") => window.toggle_fullscreen(),
            (_, "escape") => {
                if window.is_fullscreen() {
                    window.toggle_fullscreen()
                } else {
                    self.close(window)
                }
            }
            (_, "l" | "tab") => self.toggle_list(cx),
            (_, "r") => {
                let n = (self.mem.repeat + 1) % 3;
                self.repeat(n, cx);
                self.say(
                    ["no repeat", "repeats the list", "repeats this one"][n as usize],
                    if n == 2 { "repeat-once" } else { "repeat" },
                    false,
                    cx,
                )
            }
            (_, "s") => self.snap(cx),
            (_, "c") => self.next_words(cx),
            (_, "[") => self.pace(self.speed - 0.25, cx),
            (_, "]") => self.pace(self.speed + 0.25, cx),
            (_, "backspace") => self.pace(1., cx),
            (_, ".") => {
                self.m(&["frame-step"]);
                self.wake(cx)
            }
            (_, ",") => {
                self.m(&["frame-back-step"]);
                self.wake(cx)
            }
            (_, n) if n.len() == 1 && n.as_bytes()[0].is_ascii_digit() => {
                self.to(n.parse::<f64>().unwrap_or(0.) / 10. * self.secs, true)
            }
            _ => {}
        }
    }
}

/// the loudest colour of a picture, bgra
pub fn colour(b: &[u8]) -> Option<Hsla> {
    let mut sum = [0f32; 24];
    let mut most = [(0f32, 0f32); 24];
    for p in b.as_chunks::<4>().0.iter().step_by(23) {
        let c = Hsla::from(Rgba {
            r: p[2] as f32 / 255.,
            g: p[1] as f32 / 255.,
            b: p[0] as f32 / 255.,
            a: 1.,
        });
        let w = c.s * (1. - (c.l * 2. - 1.).abs());
        if p[3] < 128 || w < 0.08 {
            continue;
        }
        let i = (c.h * 24.) as usize % 24;
        sum[i] += w;
        most[i] = (most[i].0 + c.h * w, most[i].1 + c.s * w);
    }
    let (i, w) = sum
        .iter()
        .copied()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    (w > 1.).then(|| hsla(most[i].0 / w, (most[i].1 / w).clamp(0.35, 0.8), 0.55, 1.))
}

/// how loud a song is from its beginning to its end
fn waves(p: &str) -> Option<Vec<f32>> {
    const N: usize = 160;
    let b = thumbs::output(
        Command::new("ffmpeg").args([
            "-v", "error", "-t", "1800", "-i", p, "-map", "0:a:0", "-ac", "1", "-ar", "4000", "-f",
            "s16le", "-",
        ]),
        25,
    )?;
    let v: Vec<f32> = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|s| i16::from_le_bytes(*s) as f32 / 32768.)
        .collect();
    if v.len() < N {
        return None;
    }
    let r: Vec<f32> = (0..N)
        .map(|i| {
            let c = &v[i * v.len() / N..(i + 1) * v.len() / N];
            (c.iter().map(|x| x * x).sum::<f32>() / c.len().max(1) as f32).sqrt()
        })
        .collect();
    let top = r.iter().copied().fold(0.001, f32::max);
    Some(
        r.into_iter()
            .map(|x| (x / top).powf(0.8).clamp(0.04, 1.))
            .collect(),
    )
}

fn song(p: &str) -> Option<Song> {
    let v: Value = serde_json::from_slice(&thumbs::output(
        Command::new("ffprobe").args([
            "-v",
            "error",
            "-of",
            "json",
            "-show_entries",
            "format=duration:format_tags:stream_tags",
            p,
        ]),
        6,
    )?)
    .ok()?;
    let tag = |k: &str| {
        [&v["format"]["tags"], &v["streams"][0]["tags"]]
            .into_iter()
            .find_map(|t| {
                t.as_object()?
                    .iter()
                    .find(|(n, _)| n.eq_ignore_ascii_case(k))?
                    .1
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string)
            })
    };
    Some(Song {
        title: tag("title").unwrap_or_else(|| stem(p)),
        artist: tag("artist").unwrap_or_default(),
        secs: v["format"]["duration"]
            .as_str()
            .and_then(|d| d.parse().ok())
            .unwrap_or(0.),
    })
}
