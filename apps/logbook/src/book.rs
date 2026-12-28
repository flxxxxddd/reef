//! books: pdf by the tools of poppler, epub and fb2 as plain text
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use coral::input::{Input, InputEvent};
use coral::kit::*;
use coral::menu::MenuItem;
use coral::model::{ext, split_name, tilde};
use coral::motion::{glide, glide_from, key};
use coral::text::tags_off;
use coral::theme::Theme;
use coral::win::*;
use coral::{desktop, store, thumbs};
use gpui::prelude::*;
use gpui::*;
use serde::{Deserialize, Serialize};

const GAP: f32 = 14.;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Word {
    pub t: String,
    pub b: [f32; 4],
}
#[derive(Clone, Debug)]
pub enum Block {
    Head(String),
    Text(String),
    Break,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Mark {
    pub page: usize,
    pub from: usize,
    pub to: usize,
    pub text: String,
}

/// what is kept about a book
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub path: PathBuf,
    pub title: String,
    pub at: f32,
    pub of: usize,
    pub zoom: f32,
    pub dark: bool,
    pub marks: Vec<Mark>,
    pub seen: i64,
}
impl Default for Kept {
    fn default() -> Self {
        Kept {
            path: PathBuf::new(),
            title: String::new(),
            at: 0.,
            of: 0,
            zoom: 1.,
            dark: false,
            marks: vec![],
            seen: 0,
        }
    }
}

pub enum What {
    Pdf {
        sizes: Vec<(f32, f32)>,
        outline: Vec<(usize, String)>,
    },
    Text {
        blocks: Vec<Block>,
        heads: Vec<(usize, String)>,
    },
}

pub struct Book {
    id: u64,
    kept: Kept,
    what: What,
    words: Option<Arc<Vec<Vec<Word>>>>,
    y: f32,
    wheel: bool,
    pages: HashMap<(usize, u32, bool), Option<Arc<RenderImage>>>,
    asked: HashSet<(usize, u32, bool)>,
    list: ListState,
}

fn shelf() -> PathBuf {
    store::state_dir("logbook").join("books")
}
fn file_of(p: &Path) -> PathBuf {
    let h = p
        .to_string_lossy()
        .bytes()
        .fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ b as u64).wrapping_mul(0x100000001b3)
        });
    shelf().join(format!("{h:016x}.json"))
}

/// paragraphs and heads of html and of fb2
pub fn blocks(html: &str) -> Vec<Block> {
    let low = html.to_ascii_lowercase();
    let start = low.find("<body").unwrap_or(0);
    let (mut v, mut from, mut i, mut head) = (vec![], start, start, 0usize);
    let mut put = |t: &str, head: bool| {
        let t = tags_off(t);
        if !t.is_empty() {
            v.push(if head { Block::Head(t) } else { Block::Text(t) })
        }
    };
    while let Some(k) = low[i..].find('<') {
        let a = i + k;
        let Some(z) = low[a..].find('>').map(|z| a + z + 1) else {
            break;
        };
        let shut = low[a + 1..].starts_with('/');
        let name: String = low[a + 1 + shut as usize..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        if matches!(name.as_str(), "script" | "style" | "binary" | "svg") && !shut {
            put(&html[from..a], head > 0);
            i = low[z..]
                .find(&format!("</{name}"))
                .map_or(low.len(), |e| z + e);
            from = low[i..].find('>').map_or(low.len(), |e| i + e + 1);
            i = from;
            continue;
        }
        let title = matches!(
            name.as_str(),
            "h1" | "h2" | "h3" | "h4" | "title" | "subtitle"
        );
        if title
            || matches!(
                name.as_str(),
                "p" | "div"
                    | "br"
                    | "li"
                    | "section"
                    | "blockquote"
                    | "tr"
                    | "v"
                    | "text-author"
                    | "empty-line"
                    | "dd"
                    | "dt"
                    | "pre"
            )
        {
            put(&html[from..a], head > 0);
            from = z;
            if title {
                head = if shut {
                    head.saturating_sub(1)
                } else {
                    head + 1
                }
            }
        }
        i = z;
    }
    put(&html[from.min(html.len())..], false);
    v
}

fn attr(s: &str, k: &str) -> Option<String> {
    let i = s.find(&format!("{k}=\""))? + k.len() + 2;
    Some(s[i..].split('"').next()?.to_string())
}
fn inside(zip: &Path, name: &str) -> Option<String> {
    thumbs::output(
        Command::new("bsdtar").args(["-xOf"]).arg(zip).arg(
            name.replace('[', "\\[")
                .replace('*', "\\*")
                .replace('?', "\\?"),
        ),
        10,
    )
    .map(|b| String::from_utf8_lossy(&b).into_owned())
}
fn unpercent(s: &str) -> String {
    let b = s.as_bytes();
    let (mut o, mut i) = (vec![], 0);
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            o.push(v);
            i += 3
        } else {
            o.push(b[i]);
            i += 1
        }
    }
    String::from_utf8_lossy(&o).into_owned()
}

fn epub(p: &Path) -> Option<(String, Vec<Block>)> {
    let c = inside(p, "META-INF/container.xml")?;
    let opf = attr(&c[c.find("<rootfile ")?..], "full-path")?;
    let t = inside(p, &opf)?;
    let base = opf
        .rsplit_once('/')
        .map(|x| format!("{}/", x.0))
        .unwrap_or_default();
    let title = t
        .find("<dc:title")
        .and_then(|i| {
            let r = &t[i..];
            Some(tags_off(&r[r.find('>')? + 1..r.find("</dc:title")?]))
        })
        .unwrap_or_default();
    let items: HashMap<String, String> = t
        .split("<item ")
        .skip(1)
        .filter_map(|i| Some((attr(i, "id")?, attr(i, "href")?)))
        .collect();
    let mut v = vec![];
    for r in t.split("<itemref ").skip(1) {
        let Some(h) = attr(r, "idref").and_then(|i| items.get(&i).cloned()) else {
            continue;
        };
        let mut way: Vec<String> = vec![];
        for x in format!("{base}{}", unpercent(&h)).split('/') {
            match x {
                ".." => {
                    way.pop();
                }
                "." | "" => {}
                x => way.push(x.into()),
            }
        }
        if let Some(t) = inside(p, &way.join("/")) {
            let b = blocks(&t);
            if !b.is_empty() {
                if !v.is_empty() {
                    v.push(Block::Break)
                }
                v.extend(b)
            }
        }
    }
    (!v.is_empty()).then_some((title, v))
}

fn fb2(p: &Path) -> Option<(String, Vec<Block>)> {
    let b = if ext(&p.to_string_lossy()) == "zip" {
        thumbs::output(Command::new("bsdtar").arg("-xOf").arg(p), 10)?
    } else {
        std::fs::read(p).ok()?
    };
    let head = String::from_utf8_lossy(&b[..b.len().min(200)]).to_lowercase();
    let t = if head.contains("windows-1251") {
        b.iter()
            .map(|&c| match c {
                0..=127 => c as char,
                192..=255 => char::from_u32(0x410 + c as u32 - 192).unwrap(),
                168 => 'Ё',
                184 => 'ё',
                150 | 151 => '–',
                133 => '…',
                171 => '«',
                187 => '»',
                160 => ' ',
                _ => ' ',
            })
            .collect()
    } else {
        String::from_utf8_lossy(&b).into_owned()
    };
    let title = t
        .find("<book-title>")
        .and_then(|i| Some(tags_off(&t[i..i + t[i..].find("</book-title")?])))
        .unwrap_or_default();
    let v = blocks(&t);
    (!v.is_empty()).then_some((title, v))
}

/// "Page    3 size:  612 x 792 pts" and whether it lies
pub fn sizes(t: &str) -> Vec<(f32, f32)> {
    let mut v: Vec<(f32, f32)> = vec![];
    for l in t.lines().filter(|l| l.starts_with("Page ")) {
        let mut w = l.split_whitespace().skip(1);
        let (Some(n), Some(k)) = (w.next().and_then(|n| n.parse::<usize>().ok()), w.next()) else {
            continue;
        };
        let x: Vec<f32> = w.filter_map(|x| x.parse().ok()).collect();
        match k {
            "size:" if x.len() >= 2 && n == v.len() + 1 => v.push((x[0].max(1.), x[1].max(1.))),
            "rot:" if x.first().is_some_and(|r| *r as i32 % 180 != 0) => {
                if let Some(s) = v.get_mut(n - 1) {
                    *s = (s.1, s.0)
                }
            }
            _ => {}
        }
    }
    v
}

pub fn words(t: &str) -> Vec<Vec<Word>> {
    t.split("<page ")
        .skip(1)
        .map(|p| {
            p.split("<word ")
                .skip(1)
                .filter_map(|w| {
                    let n = |k: &str| attr(w, k)?.parse::<f32>().ok();
                    let b = [n("xMin")?, n("yMin")?, n("xMax")?, n("yMax")?];
                    Some(Word {
                        t: tags_off(&w[w.find('>')? + 1..w.find("</word")?]),
                        b,
                    })
                })
                .collect()
        })
        .collect()
}

/// where the words are said: page, first and last word
pub fn find(all: &[Vec<Word>], q: &str) -> Vec<(usize, usize, usize)> {
    let q = q
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let mut v = vec![];
    for (p, ws) in all.iter().enumerate() {
        let (mut t, mut at) = (String::new(), vec![]);
        for w in ws {
            at.push(t.len());
            t.push_str(&w.t.to_lowercase());
            t.push(' ')
        }
        let mut i = 0;
        while let Some(k) = t[i..].find(&q) {
            let (a, z) = (i + k, i + k + q.len());
            let word = |x: usize| at.partition_point(|s| *s <= x).saturating_sub(1);
            v.push((p, word(a), word(z - 1)));
            i = z;
            if v.len() > 3000 {
                return v;
            }
        }
    }
    v
}

fn open(p: &Path) -> Result<(String, What), String> {
    let name = p
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let low = name.to_lowercase();
    let own = split_name(&name).0.to_string();
    if low.ends_with(".pdf")
        || std::fs::File::open(p)
            .ok()
            .and_then(|mut f| {
                use std::io::Read;
                let mut b = [0; 5];
                f.read_exact(&mut b).ok()?;
                Some(&b == b"%PDF-")
            })
            .unwrap_or(false)
    {
        let f = p.display().to_string();
        let t = told_by("pdfinfo", &["-f", "1", "-l", "99999", &f], "").map_err(|e| {
            if e.to_lowercase().contains("password") {
                "this book is locked with a password".into()
            } else {
                e
            }
        })?;
        let s = sizes(&t);
        if s.is_empty() {
            return Err("there are no pages in it".into());
        }
        let title = t
            .lines()
            .find_map(|l| l.strip_prefix("Title:"))
            .map(str::trim)
            .filter(|t| t.len() > 2 && !t.to_lowercase().contains("untitled") && !t.contains('\\'))
            .map(str::to_string)
            .unwrap_or(own);
        return Ok((
            title,
            What::Pdf {
                sizes: s,
                outline: vec![],
            },
        ));
    }
    let r = if low.ends_with(".epub") {
        epub(p)
    } else if low.ends_with(".fb2") || low.ends_with(".fb2.zip") {
        fb2(p)
    } else {
        None
    };
    let (title, v) = r.ok_or("this kind of book can't be read here")?;
    let heads = v
        .iter()
        .enumerate()
        .filter_map(|(i, b)| {
            if let Block::Head(h) = b {
                Some((i, h.clone()))
            } else {
                None
            }
        })
        .collect();
    Ok((
        if title.is_empty() { own } else { title },
        What::Text { blocks: v, heads },
    ))
}

impl Book {
    fn len(&self) -> usize {
        match &self.what {
            What::Pdf { sizes, .. } => sizes.len(),
            What::Text { blocks, .. } => blocks.len(),
        }
    }
}

pub struct Books {
    core: Core<Books>,
    books: Vec<Book>,
    on: usize,
    side: usize,
    open_side: bool,
    next: u64,
    stage: Rc<Cell<Bounds<Pixels>>>,
    find: Entity<Input>,
    found: Vec<(usize, usize, usize)>,
    hit: usize,
    sel: Option<((usize, usize), (usize, usize))>,
    pulls: bool,
    recent: Vec<Kept>,
    going: usize,
    dirty: bool,
    _subs: Vec<Subscription>,
}

impl Win for Books {
    const TITLE: &'static str = "logbook";
    const ICON: &'static str = "book";
    fn core(&mut self) -> &mut Core<Self> {
        &mut self.core
    }
    fn may_close(&mut self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.keep();
        true
    }
    fn key(
        &mut self,
        k: &str,
        m: Modifiers,
        typing: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if m.control {
            match k {
                "f" => {
                    let f = self.find.read(cx).focus.clone();
                    w.focus(&f, cx);
                    self.open_side = true;
                    self.side = 2
                }
                "w" if !self.books.is_empty() => {
                    let i = self.on;
                    self.close_book(i, cx)
                }
                "tab" if self.books.len() > 1 => {
                    let n = self.books.len();
                    self.on = (self.on + if m.shift { n - 1 } else { 1 }) % n;
                    self.sel = None;
                    self.search(cx)
                }
                "c" if !typing => self.copy(cx),
                "=" | "+" => self.zoom(1.15, cx),
                "-" => self.zoom(1. / 1.15, cx),
                "0" => self.zoom(0., cx),
                _ => return false,
            }
            cx.notify();
            return true;
        }
        if typing || self.books.is_empty() {
            return false;
        }
        let high = f32::from(self.stage.get().size.height);
        match k {
            "down" | "j" => self.scroll(90., cx),
            "up" | "k" => self.scroll(-90., cx),
            "space" if m.shift => self.scroll(-high * 0.9, cx),
            "space" | "pagedown" => self.scroll(high * 0.9, cx),
            "pageup" => self.scroll(-high * 0.9, cx),
            "right" | "n" => {
                if !self.found.is_empty() && k == "n" {
                    self.next_hit(1, cx)
                } else {
                    self.turn(1, cx)
                }
            }
            "left" => self.turn(-1, cx),
            "p" => self.next_hit(-1, cx),
            "home" => self.to(0., cx),
            "end" => {
                let n = self.books[self.on].len() as f32;
                self.to(n - 0.01, cx)
            }
            "d" => self.dark(cx),
            "b" | "tab" => self.open_side = !self.open_side,
            "f" | "f11" => w.toggle_fullscreen(),
            "=" | "+" => self.zoom(1.15, cx),
            "-" => self.zoom(1. / 1.15, cx),
            "0" => self.zoom(0., cx),
            "h" => self.mark(cx),
            "escape" if self.sel.is_some() => self.sel = None,
            "escape" if w.is_fullscreen() => w.toggle_fullscreen(),
            _ => return false,
        }
        cx.notify();
        true
    }
}

impl Books {
    pub fn new(what: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Books {
        let find = cx.new(|cx| Input::new("", "find in the book", window, cx));
        let sub = cx.subscribe_in(&find, window, |s, _, e, w, cx| match e {
            InputEvent::Changed => s.search(cx),
            InputEvent::Submit | InputEvent::Down => s.next_hit(1, cx),
            InputEvent::Up => s.next_hit(-1, cx),
            InputEvent::Cancel => {
                let f = s.core.focus.clone();
                w.focus(&f, cx)
            }
            _ => {}
        });
        let mut s = Books {
            core: Core::new(window, cx),
            books: vec![],
            on: 0,
            side: 0,
            open_side: true,
            next: 0,
            stage: Default::default(),
            find,
            found: vec![],
            hit: 0,
            sel: None,
            pulls: false,
            recent: vec![],
            going: 0,
            dirty: false,
            _subs: vec![sub],
        };
        s.look(cx);
        for p in what {
            s.open(p, cx)
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                if this
                    .update(cx, |s, _| {
                        if s.dirty {
                            s.keep()
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        s
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        later(
            cx,
            || {
                let mut v: Vec<Kept> = std::fs::read_dir(shelf())
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| store::read::<Kept>(&e.path()))
                    .filter(|k| k.path.is_file())
                    .collect();
                v.sort_by_key(|k| std::cmp::Reverse(k.seen));
                v.truncate(40);
                v
            },
            |s, v, _| s.recent = v,
        );
    }

    pub fn open(&mut self, p: PathBuf, cx: &mut Context<Self>) {
        let p = std::path::absolute(&p).unwrap_or(p);
        if let Some(i) = self.books.iter().position(|b| b.kept.path == p) {
            self.on = i;
            cx.notify();
            return;
        }
        let q = p.clone();
        later(
            cx,
            move || open(&q),
            move |s, r, cx| {
                let (title, what) = match r {
                    Ok(x) => x,
                    Err(e) => {
                        s.wrong(
                            format!(
                                "{}: {e}",
                                p.file_name().unwrap_or_default().to_string_lossy()
                            ),
                            cx,
                        );
                        return;
                    }
                };
                let mut kept: Kept = store::read(&file_of(&p));
                (kept.path, kept.title, kept.seen) =
                    (p.clone(), title, jiff::Timestamp::now().as_second());
                s.next += 1;
                let id = s.next;
                let n = match &what {
                    What::Text { blocks, .. } => blocks.len(),
                    _ => 0,
                };
                let list = ListState::new(n, ListAlignment::Top, px(600.));
                let pdf = matches!(what, What::Pdf { .. });
                let at = kept.at;
                s.books.push(Book {
                    id,
                    kept,
                    what,
                    words: None,
                    y: 0.,
                    wheel: true,
                    pages: HashMap::new(),
                    asked: HashSet::new(),
                    list,
                });
                s.on = s.books.len() - 1;
                s.sel = None;
                if let Some(b) = s.books.last_mut() {
                    b.kept.of = b.len()
                }
                s.to(at, cx);
                s.keep();
                if pdf {
                    let f = p.display().to_string();
                    let g = f.clone();
                    later(
                        cx,
                        move || {
                            told_by("pdftotext", &["-bbox", &f, "-"], "")
                                .map(|t| words(&t))
                                .unwrap_or_default()
                        },
                        move |s, w, cx| {
                            if let Some(b) = s.books.iter_mut().find(|b| b.id == id) {
                                b.words = Some(Arc::new(w))
                            }
                            s.search(cx)
                        },
                    );
                    later(
                        cx,
                        move || {
                            told_by("pdftohtml", &["-xml", "-i", "-stdout", &g], "")
                                .unwrap_or_default()
                        },
                        move |s, t, _| {
                            if let Some(What::Pdf { outline, .. }) =
                                s.books.iter_mut().find(|b| b.id == id).map(|b| &mut b.what)
                            {
                                *outline = t
                                    .split("<item page=\"")
                                    .skip(1)
                                    .filter_map(|x| {
                                        Some((
                                            x.split('"')
                                                .next()?
                                                .parse::<usize>()
                                                .ok()?
                                                .saturating_sub(1),
                                            tags_off(&x[x.find('>')? + 1..x.find("</item")?]),
                                        ))
                                    })
                                    .collect();
                            }
                        },
                    );
                }
            },
        );
    }

    fn close_book(&mut self, i: usize, cx: &mut Context<Self>) {
        self.keep();
        let b = self.books.remove(i);
        for i in b.pages.into_values().flatten() {
            cx.drop_image(i, None)
        }
        self.on = self.on.min(self.books.len().saturating_sub(1));
        self.sel = None;
        self.found.clear();
        self.look(cx)
    }
    fn keep(&mut self) {
        self.dirty = false;
        for b in &self.books {
            store::write(&file_of(&b.kept.path), &b.kept)
        }
    }
    fn book(&mut self) -> Option<&mut Book> {
        self.books.get_mut(self.on)
    }

    // ─── where the pages are ───

    fn width(&self, b: &Book) -> f32 {
        let w = f32::from(self.stage.get().size.width).max(200.);
        ((w - 60.).min(1000.) * b.kept.zoom).max(120.)
    }
    /// top and height of every page
    fn tops(&self, b: &Book) -> Vec<(f32, f32)> {
        let What::Pdf { sizes, .. } = &b.what else {
            return vec![];
        };
        let (w, most) = (self.width(b), sizes.iter().map(|s| s.0).fold(1., f32::max));
        let mut y = GAP;
        sizes
            .iter()
            .map(|s| {
                let h = s.1 / most * w;
                let r = (y, h);
                y += h + GAP;
                r
            })
            .collect()
    }
    fn high(&self) -> f32 {
        f32::from(self.stage.get().size.height)
    }

    /// a page and a part of it to the top
    pub fn to(&mut self, at: f32, cx: &mut Context<Self>) {
        let Some(b) = self.books.get(self.on) else {
            return;
        };
        let i = (at.max(0.) as usize).min(b.len().saturating_sub(1));
        let y = self
            .tops(b)
            .get(i)
            .map(|t| t.0 - GAP / 2. + t.1 * at.fract())
            .unwrap_or(0.);
        let b = &mut self.books[self.on];
        b.kept.at = i as f32 + at.fract();
        b.y = y;
        b.wheel = false;
        b.list.scroll_to(ListOffset {
            item_ix: i,
            offset_in_item: px(0.),
        });
        self.dirty = true;
        cx.notify();
    }

    fn scroll(&mut self, d: f32, cx: &mut Context<Self>) {
        let Some(b) = self.books.get(self.on) else {
            return;
        };
        if matches!(b.what, What::Text { .. }) {
            b.list.scroll_by(px(d));
            let at = b.list.logical_scroll_top().item_ix as f32;
            self.books[self.on].kept.at = at;
            self.dirty = true;
            cx.notify();
            return;
        }
        let tops = self.tops(b);
        let end = tops.last().map(|t| t.0 + t.1 + GAP).unwrap_or(0.);
        let y = (b.y + d).clamp(0., (end - self.high()).max(0.));
        let i = tops.partition_point(|t| t.0 <= y + GAP).saturating_sub(1);
        let at = i as f32 + ((y + GAP / 2. - tops[i].0) / tops[i].1).clamp(0., 0.999);
        let b = &mut self.books[self.on];
        (b.y, b.kept.at) = (y, at);
        self.dirty = true;
        cx.notify();
    }

    fn turn(&mut self, d: isize, cx: &mut Context<Self>) {
        if let Some(b) = self.books.get(self.on) {
            let i = (b.kept.at + 0.02) as isize + d;
            self.to(i.clamp(0, b.len() as isize - 1) as f32, cx)
        }
    }
    fn zoom(&mut self, k: f32, cx: &mut Context<Self>) {
        let Some(b) = self.book() else { return };
        b.kept.zoom = if k == 0. {
            1.
        } else {
            (b.kept.zoom * k).clamp(0.4, 4.)
        };
        let at = b.kept.at;
        self.to(at, cx)
    }
    fn dark(&mut self, cx: &mut Context<Self>) {
        if let Some(b) = self.book() {
            b.kept.dark = !b.kept.dark
        }
        self.dirty = true;
        cx.notify()
    }

    /// the picture of a page, as wide as it is seen
    fn page(&mut self, i: usize, wide: u32, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        let b = self.books.get_mut(self.on)?;
        let k = (i, wide, b.kept.dark);
        if let Some(x) = b.pages.get(&k) {
            return x.clone();
        }
        // something else of this page until then
        let other = b
            .pages
            .iter()
            .find(|(o, x)| o.0 == i && o.2 == k.2 && x.is_some())
            .and_then(|x| x.1.clone());
        if self.going < 3 && b.asked.insert(k) {
            self.going += 1;
            let (p, id) = (b.kept.path.clone(), b.id);
            later(
                cx,
                move || {
                    let n = (i + 1).to_string();
                    let b = thumbs::output(
                        Command::new("pdftoppm")
                            .args([
                                "-png",
                                "-singlefile",
                                "-f",
                                &n,
                                "-l",
                                &n,
                                "-scale-to-x",
                                &wide.to_string(),
                                "-scale-to-y",
                                "-1",
                            ])
                            .arg(&p),
                        25,
                    )?;
                    let mut m = image::load_from_memory(&b).ok()?;
                    if k.2 {
                        // dark paper with soft letters; pictures keep their hue
                        let mut r = m.to_rgb8();
                        for p in r.pixels_mut() {
                            let [r, g, b] = p.0.map(|c| c as i32);
                            let l = r.max(g).max(b) + r.min(g).min(b);
                            p.0 = [r, g, b]
                                .map(|c| (26 + (c + 255 - l).clamp(0, 255) * 200 / 255) as u8)
                        }
                        m = r.into();
                    }
                    Some(Arc::new(thumbs::render(m)))
                },
                move |s, r, cx| {
                    s.going -= 1;
                    let Some(b) = s.books.iter_mut().find(|b| b.id == id) else {
                        return;
                    };
                    b.asked.remove(&k);
                    b.pages.insert(k, r);
                    // far pages and other sizes go
                    let now = b.kept.at as usize;
                    let gone: Vec<_> = b
                        .pages
                        .keys()
                        .filter(|x| x.0.abs_diff(now) > 6 || x.0 == k.0 && **x != k)
                        .copied()
                        .collect();
                    for g in gone {
                        if let Some(Some(i)) = b.pages.remove(&g) {
                            cx.drop_image(i, None)
                        }
                    }
                },
            );
        }
        other
    }

    // ─── words ───

    fn search(&mut self, cx: &mut Context<Self>) {
        let q = self.find.read(cx).text().to_string();
        self.found = match self.books.get(self.on) {
            Some(Book { words: Some(w), .. }) => find(w, &q),
            Some(Book {
                what: What::Text { blocks, .. },
                ..
            }) if !q.trim().is_empty() => {
                let q = q.trim().to_lowercase();
                blocks.iter().enumerate().filter(|(_, b)| matches!(b, Block::Head(t) | Block::Text(t) if t.to_lowercase().contains(&q))).map(|(i, _)| (i, 0, 0)).collect()
            }
            _ => vec![],
        };
        // the first one from here on
        let now = self.books.get(self.on).map_or(0, |b| b.kept.at as usize);
        self.hit = self.found.iter().position(|f| f.0 >= now).unwrap_or(0);
        if !self.found.is_empty() {
            self.show_hit(cx)
        }
        cx.notify();
    }
    fn next_hit(&mut self, d: isize, cx: &mut Context<Self>) {
        let n = self.found.len() as isize;
        if n > 0 {
            self.hit = (self.hit as isize + d).rem_euclid(n) as usize;
            self.show_hit(cx)
        }
    }
    fn show_hit(&mut self, cx: &mut Context<Self>) {
        let Some(&(p, a, _)) = self.found.get(self.hit) else {
            return;
        };
        self.show_word(p, a, cx)
    }
    fn show_word(&mut self, p: usize, a: usize, cx: &mut Context<Self>) {
        let part = self
            .books
            .get(self.on)
            .and_then(|b| {
                let What::Pdf { sizes, .. } = &b.what else {
                    return None;
                };
                Some(b.words.as_ref()?.get(p)?.get(a)?.b[1] / sizes.get(p)?.1)
            })
            .unwrap_or(0.);
        self.to(p as f32 + (part - 0.12).clamp(0., 0.95), cx);
    }

    fn word_at(&self, p: Point<Pixels>) -> Option<(usize, usize)> {
        let b = self.books.get(self.on)?;
        let What::Pdf { sizes, .. } = &b.what else {
            return None;
        };
        let (s, w) = (self.stage.get(), self.width(b));
        let most = sizes.iter().map(|s| s.0).fold(1., f32::max);
        let (x, y) = (
            f32::from(p.x - s.origin.x),
            f32::from(p.y - s.origin.y) + b.y,
        );
        let tops = self.tops(b);
        let i = tops.partition_point(|t| t.0 <= y).saturating_sub(1);
        let k = w / most;
        let left = (f32::from(s.size.width) - sizes[i].0 * k) / 2.;
        let (px, py) = ((x - left) / k, (y - tops[i].0) / k);
        let ws = b.words.as_ref()?.get(i)?;
        let far = |w: &Word| {
            let dx = (w.b[0] - px).max(px - w.b[2]).max(0.);
            let dy = (w.b[1] - py).max(py - w.b[3]).max(0.);
            dx + dy * 4.
        };
        let (n, w) = ws
            .iter()
            .enumerate()
            .min_by(|a, b| far(a.1).total_cmp(&far(b.1)))?;
        (far(w) < 260.).then_some((i, n))
    }

    fn chosen(&self) -> Option<((usize, usize), (usize, usize))> {
        self.sel.map(|(a, b)| (a.min(b), a.max(b)))
    }
    fn text_of(&self, a: (usize, usize), z: (usize, usize)) -> String {
        let Some(w) = self.books.get(self.on).and_then(|b| b.words.clone()) else {
            return String::new();
        };
        let mut o = String::new();
        for p in a.0..=z.0.min(w.len().saturating_sub(1)) {
            let (f, t) = (
                if p == a.0 { a.1 } else { 0 },
                if p == z.0 { z.1 + 1 } else { w[p].len() },
            );
            let mut last: Option<&Word> = None;
            for x in w[p].get(f..t.min(w[p].len())).unwrap_or(&[]) {
                if let Some(l) = last {
                    o.push(if x.b[1] > l.b[3] - 1. { '\n' } else { ' ' })
                }
                o.push_str(&x.t);
                last = Some(x)
            }
            if p < z.0 {
                o.push('\n')
            }
        }
        o
    }
    fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some((a, z)) = self.chosen() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.text_of(a, z)));
            self.say("in the clipboard", "copy", cx)
        }
    }
    /// the chosen words stay marked, without them the page is
    fn mark(&mut self, cx: &mut Context<Self>) {
        let m = match self.chosen() {
            Some((a, z)) => {
                let z = if z.0 == a.0 { z } else { (a.0, usize::MAX - 1) };
                Mark {
                    page: a.0,
                    from: a.1,
                    to: z.1,
                    text: self.text_of(a, z).chars().take(400).collect(),
                }
            }
            None => {
                let Some(b) = self.books.get(self.on) else {
                    return;
                };
                Mark {
                    page: b.kept.at as usize,
                    from: 1,
                    to: 0,
                    text: String::new(),
                }
            }
        };
        self.sel = None;
        let Some(b) = self.book() else { return };
        if let Some(i) = b.kept.marks.iter().position(|x| *x == m) {
            b.kept.marks.remove(i);
        } else {
            b.kept.marks.push(m);
            b.kept.marks.sort_by_key(|m| (m.page, m.from))
        }
        self.keep();
        self.say("kept in the notes", "bookmark", cx);
    }

    // ─── drawing ───

    fn shelf_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        if self.recent.is_empty() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.))
                .child(
                    div()
                        .size(px(92.))
                        .rounded_full()
                        .bg(t.accent.alpha(0.1))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon("book", 40., t.accent)),
                )
                .child(bold("drop a book here", 15.))
                .child(soft("pdf, epub, fb2", t))
                .into_any_element();
        }
        div()
            .id("shelf")
            .size_full()
            .overflow_y_scroll()
            .px(px(20.))
            .pb(px(20.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(label("read lately", t).text_color(t.accent))
            .children(self.recent.clone().into_iter().enumerate().map(|(i, k)| {
                let part = if k.of > 1 {
                    k.at / (k.of - 1) as f32
                } else {
                    0.
                };
                let p = k.path.clone();
                let id = ElementId::from(("book", i));
                let kk = key(&id);
                coral::kit::warmed(card(t).id(id), kk)
                    .flex_none()
                    .p(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .cursor_pointer()
                    .bg(coral::theme::mix(
                        t.card,
                        t.control,
                        coral::motion::warm(kk),
                    ))
                    .child(icon("book", 24., t.accent))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(5.))
                            .child(one(k.title.clone()).font_weight(FontWeight::SEMIBOLD))
                            .child(one(tilde(&k.path)).text_size(px(11.5)).text_color(t.muted))
                            .child(meter(&k.path, part, t.accent, t)),
                    )
                    .child(soft(format!("{:.0} %", part * 100.), t))
                    .on_click(cx.listener(move |s, _, _, cx| s.open(p.clone(), cx)))
            }))
            .into_any_element()
    }

    fn pdf_view(&mut self, t: &Theme, dots: f32, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(b) = self.books.get(self.on) else {
            return vec![];
        };
        let What::Pdf { sizes, .. } = &b.what else {
            return vec![];
        };
        let (sizes, words, dark, marks) = (
            sizes.clone(),
            b.words.clone(),
            b.kept.dark,
            b.kept.marks.clone(),
        );
        let (w, tops, high) = (self.width(b), self.tops(b), self.high());
        let y = glide(
            key(("scroll", b.id)),
            b.y,
            if b.wheel { 1. } else { 260. },
            0.,
        );
        let (sw, most) = (
            f32::from(self.stage.get().size.width),
            sizes.iter().map(|s| s.0).fold(1., f32::max),
        );
        let k = w / most;
        let first = tops.partition_point(|x| x.0 + x.1 < y - 200.);
        let chosen = self.chosen();
        let (found, hit) = (self.found.clone(), self.hit);
        let mut out = vec![];
        for i in first..sizes.len() {
            let (top, h) = tops[i];
            if top > y + high + 300. {
                break;
            }
            let pw = sizes[i].0 * k;
            let img_ = self.page(i, ((pw * dots) as u32).clamp(100, 4000), cx);
            let paper = if dark { hsla(0., 0., 0.1, 1.) } else { white() };
            let ws = words
                .as_ref()
                .and_then(|w| w.get(i))
                .cloned()
                .unwrap_or_default();
            let mut spots: Vec<(usize, usize, Hsla)> = marks
                .iter()
                .filter(|m| m.page == i && m.from <= m.to)
                .map(|m| (m.from, m.to, hsla(0.14, 0.9, 0.55, 0.32)))
                .collect();
            spots.extend(
                found
                    .iter()
                    .enumerate()
                    .filter(|f| f.1.0 == i)
                    .map(|(n, f)| (f.1, f.2, t.accent.alpha(if n == hit { 0.6 } else { 0.28 }))),
            );
            if let Some((a, z)) = chosen
                && a.0 <= i
                && z.0 >= i
            {
                spots.push((
                    if a.0 == i { a.1 } else { 0 },
                    if z.0 == i { z.1 } else { usize::MAX - 1 },
                    t.accent.alpha(0.36),
                ))
            }
            let flagged = marks.iter().any(|m| m.page == i && m.from > m.to);
            out.push(
                div()
                    .absolute()
                    .left(px((sw - pw) / 2.))
                    .top(px(top - y))
                    .w(px(pw))
                    .h(px(h))
                    .bg(paper)
                    .rounded(px(4.))
                    .shadow(t.shadow())
                    .overflow_hidden()
                    .children(img_.map(|i| {
                        div()
                            .absolute()
                            .size_full()
                            .child(img(i).size_full().object_fit(ObjectFit::Fill))
                    }))
                    .when(!spots.is_empty(), |d| {
                        d.child(
                            canvas(
                                |_, _, _| {},
                                move |b, _, w, _| {
                                    for (a, z, c) in &spots {
                                        let mut line: Option<[f32; 4]> = None;
                                        let mut put = |l: [f32; 4]| {
                                            w.paint_quad(
                                                fill(
                                                    Bounds::new(
                                                        b.origin
                                                            + point(
                                                                px(l[0] * k - 1.),
                                                                px(l[1] * k),
                                                            ),
                                                        size(
                                                            px((l[2] - l[0]) * k + 2.),
                                                            px((l[3] - l[1]) * k),
                                                        ),
                                                    ),
                                                    *c,
                                                )
                                                .corner_radii(px(3.)),
                                            )
                                        };
                                        for x in ws
                                            .get(*a..z.saturating_add(1).min(ws.len()))
                                            .unwrap_or(&[])
                                        {
                                            match &mut line {
                                                Some(l)
                                                    if (x.b[1] - l[1]).abs() < 3.
                                                        && x.b[0] >= l[0] =>
                                                {
                                                    l[2] = l[2].max(x.b[2]);
                                                    l[3] = l[3].max(x.b[3])
                                                }
                                                _ => {
                                                    if let Some(l) = line.replace(x.b) {
                                                        put(l)
                                                    }
                                                }
                                            }
                                        }
                                        if let Some(l) = line {
                                            put(l)
                                        }
                                    }
                                },
                            )
                            .absolute()
                            .size_full(),
                        )
                    })
                    .when(flagged, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top(px(8.))
                                .right(px(10.))
                                .child(icon("bookmark", 22., t.accent)),
                        )
                    })
                    .into_any_element(),
            );
        }
        out
    }

    fn side_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(b) = self.books.get(self.on) else {
            return div().into_any_element();
        };
        let heads = match &b.what {
            What::Pdf { outline, .. } => outline.clone(),
            What::Text { heads, .. } => heads.clone(),
        };
        let (now, pdf, marks, words) = (
            b.kept.at as usize,
            matches!(b.what, What::Pdf { .. }),
            b.kept.marks.clone(),
            b.words.clone(),
        );
        let line = |id: ElementId, text: String, page: usize, on: bool| {
            side_row(id, if on { "chevron-right" } else { "minus" }, text, on, t)
                .h(px(32.))
                .when(pdf, |d| {
                    d.child(soft((page + 1).to_string(), t).flex_none())
                })
        };
        let mut d = div()
            .id("side")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(8.))
            .pb(px(10.))
            .flex()
            .flex_col()
            .gap(px(1.));
        match self.side {
            0 => {
                let cur = heads.iter().rposition(|h| h.0 <= now);
                if heads.is_empty() {
                    d = d.child(soft("no contents in this book", t).p(px(10.)))
                }
                for (i, (p, h)) in heads.into_iter().take(800).enumerate() {
                    d = d.child(
                        line(("head", i).into(), h, p, cur == Some(i))
                            .on_click(cx.listener(move |s, _, _, cx| s.to(p as f32, cx))),
                    )
                }
            }
            1 => {
                if marks.is_empty() {
                    d = d.child(
                        soft(
                            "choose words with the mouse and press h, or press h to keep the page",
                            t,
                        )
                        .p(px(10.)),
                    )
                }
                for (i, m) in marks.into_iter().enumerate() {
                    let (p, a, whole) = (m.page, m.from, m.from > m.to);
                    d =
                        d.child(
                            card(t)
                                .flex_none()
                                .id(("mark", i))
                                .p(px(11.))
                                .mb(px(6.))
                                .cursor_pointer()
                                .flex()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(div().line_clamp(5).child(if whole {
                                            "the page".to_string()
                                        } else {
                                            m.text.clone()
                                        }))
                                        .child(soft(format!("page {}", p + 1), t)),
                                )
                                .child(round(("unmark", i), "x", 24., false, t).on_click(
                                    cx.listener(move |s, _, _, cx| {
                                        cx.stop_propagation();
                                        if let Some(b) = s.book() {
                                            b.kept.marks.remove(i);
                                        }
                                        s.keep();
                                        cx.notify()
                                    }),
                                ))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    if whole {
                                        s.to(p as f32, cx)
                                    } else {
                                        s.show_word(p, a, cx)
                                    }
                                })),
                        );
                }
            }
            _ => {
                let found = self.found.clone();
                if found.is_empty() {
                    d = d.child(
                        soft(
                            if self.find.read(cx).text().is_empty() {
                                "type above to search"
                            } else {
                                "nothing found"
                            },
                            t,
                        )
                        .p(px(10.)),
                    )
                }
                for (i, (p, a, z)) in found.into_iter().take(300).enumerate() {
                    let text = words
                        .as_ref()
                        .and_then(|w| w.get(p))
                        .map(|w| {
                            w[a.saturating_sub(3)..(z + 6).min(w.len())]
                                .iter()
                                .map(|x| x.t.as_str())
                                .collect::<Vec<_>>()
                                .join(" ")
                        })
                        .unwrap_or_else(|| match self.books.get(self.on).map(|b| &b.what) {
                            Some(What::Text { blocks, .. }) => match blocks.get(p) {
                                Some(Block::Head(x) | Block::Text(x)) => {
                                    x.chars().take(90).collect()
                                }
                                _ => String::new(),
                            },
                            _ => String::new(),
                        });
                    d = d.child(line(("hit", i).into(), text, p, i == self.hit).on_click(
                        cx.listener(move |s, _, _, cx| {
                            s.hit = i;
                            s.show_hit(cx)
                        }),
                    ));
                }
            }
        }
        let n = self.found.len();
        div()
            .w(px(262.))
            .h_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().px(px(10.)).child(tabs(
                "side-tab",
                &["contents", "notes", "found"],
                self.side,
                78.,
                t,
                cx,
                |s, i, _, _| s.side = i,
            )))
            .child(
                div().px(px(10.)).child(
                    field(t)
                        .child(icon("search", 15., t.muted))
                        .child(self.find.clone())
                        .when(n > 0, |d| d.child(soft(format!("{}/{n}", self.hit + 1), t))),
                ),
            )
            .child(d)
            .into_any_element()
    }
}

impl Render for Books {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = begin(self, window, cx);
        let title = self
            .books
            .get(self.on)
            .map(|b| b.kept.title.clone())
            .unwrap_or(Self::TITLE.into());
        let set = self.stage.clone();
        let dots = window.scale_factor();
        let part = glide(
            key("side-part"),
            if self.open_side && !self.books.is_empty() && !window.is_fullscreen() {
                1.
            } else {
                0.
            },
            300.,
            0.,
        );
        let body = if self.books.is_empty() {
            self.shelf_view(&t, cx)
        } else {
            let text = match &self.books[self.on].what {
                What::Text { blocks, .. } => {
                    let b = &self.books[self.on];
                    Some((
                        blocks.clone(),
                        b.list.clone(),
                        b.kept.zoom,
                        self.find.read(cx).text().trim().to_lowercase(),
                    ))
                }
                _ => None,
            };
            let mut stage = div()
                .id("stage")
                .debug_selector(|| "stage".into())
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_hidden()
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
                );
            if let Some((blocks, l, zoom, q)) = text {
                let (blocks, th) = (Rc::new(blocks), t.clone());
                let paper = self.books[self.on].kept.dark;
                stage = stage.when(paper, |d| d.bg(black().alpha(0.35))).child(
                    list(l, move |i, _, _| {
                        let mut d = div().w_full().flex().justify_center().px(px(24.));
                        let b = div().w_full().max_w(px(720. * zoom.max(0.7)));
                        match &blocks[i] {
                            Block::Head(x) => {
                                d = d.pt(px(26.)).pb(px(10.)).child(
                                    b.text_size(px(23. * zoom))
                                        .line_height(px(30. * zoom))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(th.accent)
                                        .child(x.clone()),
                                )
                            }
                            Block::Text(x) => {
                                let lit = !q.is_empty() && x.to_lowercase().contains(&q);
                                d = d.py(px(6. * zoom)).child(
                                    b.text_size(px(16.5 * zoom))
                                        .line_height(px(27. * zoom))
                                        .when(lit, |b| b.bg(th.accent.alpha(0.16)).rounded(px(6.)))
                                        .child(x.clone()),
                                )
                            }
                            Block::Break => d = d.py(px(26.)).child(b.h(px(1.)).bg(th.line)),
                        }
                        d.into_any_element()
                    })
                    .size_full(),
                );
            } else {
                for p in self.pdf_view(&t, dots, cx) {
                    stage = stage.child(p)
                }
            }
            let stage = stage
                .cursor(CursorStyle::IBeam)
                .on_scroll(cx.listener(|s, e: &ScrollEvent, _, cx| {
                    let d = e.delta.pixel_delta(px(48.));
                    if e.modifiers.control {
                        s.zoom(if d.y > px(0.) { 1.1 } else { 1. / 1.1 }, cx)
                    } else {
                        let fine = e.delta.precise();
                        if let Some(b) = s.book() {
                            b.wheel = fine;
                            if matches!(b.what, What::Text { .. }) {
                                b.kept.at = b.list.logical_scroll_top().item_ix as f32;
                                s.dirty = true;
                                return;
                            }
                        }
                        s.scroll(-f32::from(d.y) * if fine { 1. } else { 1.6 }, cx)
                    }
                    cx.stop_propagation();
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, e: &MouseDownEvent, w, cx| {
                        let f = s.core.focus.clone();
                        w.focus(&f, cx);
                        s.sel = None;
                        s.pulls = false;
                        if let Some(x) = s.word_at(e.position) {
                            if e.click_count == 2 {
                                s.sel = Some((x, x))
                            } else {
                                s.pulls = true;
                                s.sel = None;
                                s.found.shrink_to_fit();
                                s.core.menu = None;
                                PULL.set(Some(x))
                            }
                        }
                        cx.notify()
                    }),
                )
                .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                    if s.pulls
                        && e.pressed_button == Some(MouseButton::Left)
                        && let Some(a) = PULL.get()
                        && let Some(z) = s.word_at(e.position)
                        && (a != z || s.sel.is_some())
                    {
                        s.sel = Some((a, z));
                        cx.notify()
                    }
                }))
                .on_mouse_up(MouseButton::Left, cx.listener(|s, _, _, _| s.pulls = false))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|s, e: &MouseDownEvent, w, cx| {
                        let mut m = vec![];
                        if s.sel.is_some() {
                            m.extend([
                                MenuItem::act("copy", "copy", "ctrl c", |s: &mut Self, _, cx| {
                                    s.copy(cx)
                                }),
                                MenuItem::act(
                                    "mark these words",
                                    "highlight",
                                    "h",
                                    |s: &mut Self, _, cx| s.mark(cx),
                                ),
                            ])
                        } else {
                            m.push(MenuItem::act(
                                "keep this page",
                                "bookmark",
                                "h",
                                |s: &mut Self, _, cx| s.mark(cx),
                            ))
                        }
                        m.push(MenuItem::Line);
                        m.push(MenuItem::act(
                            "show in its folder",
                            "folder-open",
                            "",
                            |s: &mut Self, _, cx| {
                                if let Some(p) =
                                    s.books.get(s.on).map(|b| b.kept.path.display().to_string())
                                    && let Err(e) = desktop::show(Path::new(&p))
                                {
                                    s.wrong(e, cx)
                                }
                            },
                        ));
                        s.popup(e.position, m, w, cx);
                    }),
                );
            div()
                .size_full()
                .flex()
                .flex_col()
                .when(self.books.len() > 1, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .px(px(12.))
                            .pb(px(8.))
                            .flex()
                            .gap(px(6.))
                            .children((0..self.books.len()).map(|i| {
                                let on = i == self.on;
                                side_row(
                                    ("tab", i),
                                    "book",
                                    self.books[i].kept.title.clone(),
                                    on,
                                    &t,
                                )
                                .h(px(32.))
                                .flex_1()
                                .max_w(px(230.))
                                .min_w_0()
                                .bg(if on { t.accent.alpha(0.2) } else { t.card })
                                .child(round(("shut", i), "x", 22., false, &t).on_click(
                                    cx.listener(move |s, _, _, cx| {
                                        cx.stop_propagation();
                                        s.close_book(i, cx);
                                        cx.notify()
                                    }),
                                ))
                                .on_click(cx.listener(
                                    move |s, _, _, cx| {
                                        s.on = i;
                                        s.sel = None;
                                        s.search(cx)
                                    },
                                ))
                            })),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .when(part > 0.01, |d| {
                            d.child(
                                div()
                                    .flex_none()
                                    .w(px(262. * part))
                                    .h_full()
                                    .overflow_hidden()
                                    .opacity(part)
                                    .child(self.side_view(&t, cx)),
                            )
                        })
                        .child(stage),
                )
                .into_any_element()
        };
        let there = !self.books.is_empty();
        let (at, of, dark, pdf) = self
            .books
            .get(self.on)
            .map(|b| {
                (
                    b.kept.at as usize + 1,
                    b.len(),
                    b.kept.dark,
                    matches!(b.what, What::Pdf { .. }),
                )
            })
            .unwrap_or((0, 0, false, true));
        let mut head = vec![space()];
        if there {
            head.push(
                soft(
                    if pdf {
                        format!("{at} of {of}")
                    } else {
                        format!("{} %", at * 100 / of.max(1))
                    },
                    &t,
                )
                .flex_none()
                .mr(px(8.))
                .into_any_element(),
            );
            head.push(
                round("smaller", "zoom-out", 34., false, &t)
                    .on_click(cx.listener(|s, _, _, cx| s.zoom(1. / 1.15, cx)))
                    .into_any_element(),
            );
            head.push(
                round("larger", "zoom-in", 34., false, &t)
                    .on_click(cx.listener(|s, _, _, cx| s.zoom(1.15, cx)))
                    .into_any_element(),
            );
            head.push(
                round("dark", if dark { "moon" } else { "sun" }, 34., dark, &t)
                    .on_click(cx.listener(|s, _, _, cx| s.dark(cx)))
                    .into_any_element(),
            );
            head.push(
                round("keep", "bookmark", 34., false, &t)
                    .on_click(cx.listener(|s, _, _, cx| s.mark(cx)))
                    .into_any_element(),
            );
            head.push(
                round("side-open", "layout-sidebar", 34., self.open_side, &t)
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.open_side = !s.open_side;
                        cx.notify()
                    }))
                    .into_any_element(),
            );
        }
        let glow = t.accent.alpha(0.16);
        let come = glide_from(key(("book-in", self.on, there)), 0.3, 1., 260., 0.);
        let body = div()
            .id("drop")
            .size_full()
            .opacity(come)
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(glow))
            .on_drop(cx.listener(|s, d: &ExternalPaths, _, cx| {
                for p in d.paths() {
                    s.open(p.clone(), cx)
                }
            }))
            .child(body);
        frame(self, title, head, body, window, &t, cx)
    }
}

thread_local! { static PULL: Cell<Option<(usize, usize)>> = const { Cell::new(None) }; }

#[cfg(test)]
impl Books {
    pub fn state(&self) -> (usize, usize, usize) {
        (
            self.books.len(),
            self.books.get(self.on).map_or(0, |b| b.kept.at as usize),
            self.found.len(),
        )
    }
    pub fn ready(&self) -> bool {
        self.books.first().is_some_and(|b| {
            b.words.is_some()
                && b.pages.values().any(Option::is_some)
                && matches!(&b.what, What::Pdf { outline, .. } if outline.len() == 1)
        })
    }
    pub fn marks(&self) -> Vec<Mark> {
        self.books[self.on].kept.marks.clone()
    }
    pub fn shelf_len(&self) -> usize {
        self.recent.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    #[test]
    fn texts() {
        let v = blocks(
            "<html><head><title>no</title><style>p{}</style></head><body><h1>One &amp; two</h1><p>Hello <b>brave</b>\n world&#33;</p><script>x<y</script><p>&laquo;end&raquo;</p>tail</body>",
        );
        let s: Vec<String> = v
            .iter()
            .map(|b| match b {
                Block::Head(x) => format!("#{x}"),
                Block::Text(x) => x.clone(),
                Block::Break => "-".into(),
            })
            .collect();
        assert_eq!(s, ["#One & two", "Hello brave world!", "«end»", "tail"]);
        assert_eq!(tags_off("a &unknown; & b"), "a &unknown; & b");
        assert_eq!(unpercent("a%20b%D1%8F"), "a bя");
    }
    #[test]
    fn a_page_that_lies() {
        assert_eq!(
            sizes(
                "Pages: 2\nPage    1 size:  612 x 792 pts (letter)\nPage    1 rot:   0\nPage    2 size:  100.5 x 200 pts\nPage    2 rot:   90\n"
            ),
            [(612., 792.), (200., 100.5)]
        )
    }
    #[test]
    fn words_over_words() {
        let w = |t: &str| Word {
            t: t.into(),
            b: [0.; 4],
        };
        let all = [
            vec![w("Brave"), w("new"), w("World")],
            vec![w("the"), w("new"), w("world,")],
        ];
        assert_eq!(find(&all, "new  wor"), [(0, 1, 2), (1, 1, 2)]);
        assert_eq!(find(&all, "brave"), [(0, 0, 0)]);
        assert!(find(&all, " ").is_empty());
    }
}
