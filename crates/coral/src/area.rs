//! many lines of text to write in, with the signs of markdown drawn as they are meant
use std::ops::Range;

use gpui::*;
use unicode_segmentation::UnicodeSegmentation;

use crate::theme::{Theme, mix};

#[derive(Clone, Debug, PartialEq)]
pub enum AreaEvent {
    Changed,
    Leave,
    /// ctrl and a click, or ctrl and enter: what stands at this place is wanted
    Follow(usize),
    /// a picture from the clipboard
    Picture(Image),
}

struct Row {
    at: usize,
    line: WrappedLine,
    top: Pixels,
    high: Pixels,
}

pub struct Area {
    pub focus: FocusHandle,
    text: String,
    sel: Range<usize>,
    back: bool,
    marked: Option<Range<usize>>,
    goal: Option<Pixels>,
    rows: Vec<Row>,
    bounds: Option<Bounds<Pixels>>,
    undo: Vec<(String, Range<usize>)>,
    redo: Vec<(String, Range<usize>)>,
    typed: bool,
    drag: bool,
    blink: bool,
    show: bool,
    pub scroll: ScrollHandle,
    _tasks: Vec<Task<()>>,
    _subs: Vec<Subscription>,
}
impl EventEmitter<AreaEvent> for Area {}

/// how a line looks: its size, its height, and pieces of it
fn dress(l: &str, t: &Theme, font: &Font) -> (f32, f32, Vec<TextRun>) {
    let head = l.bytes().take_while(|b| *b == b'#').count();
    let head = if (1..=6).contains(&head) && l[head..].starts_with(' ') {
        head
    } else {
        0
    };
    let (size, high) = match head {
        1 => (25., 36.),
        2 => (20.5, 31.),
        3 => (17.5, 28.),
        _ => (15., 25.),
    };
    let mut f = font.clone();
    if head > 0 {
        f.weight = FontWeight::BOLD
    }
    let quiet = t.muted.alpha(0.6);
    let run = |n: usize, f: &Font, c: Hsla, bg: Option<Hsla>, cut: bool| TextRun {
        len: n,
        font: f.clone(),
        color: c,
        background_color: bg,
        underline: None,
        strikethrough: cut.then(|| StrikethroughStyle {
            thickness: px(1.),
            color: Some(quiet),
        }),
    };
    let mut v = vec![];
    let mut i = 0;
    let (mut base, mut cut) = (if head > 0 { t.accent } else { t.fg }, false);
    if head > 0 {
        v.push(run(head + 1, &f, quiet, None, false));
        i = head + 1
    }
    let lead = l.len() - l.trim_start().len();
    let r = &l[lead..];
    if head == 0 {
        if let Some(b) = r.strip_prefix("- [").or_else(|| r.strip_prefix("* ["))
            && b.len() > 1
            && b.is_char_boundary(1)
            && b[1..].starts_with(']')
        {
            let done = !b.starts_with(' ');
            let mut m = font.clone();
            m.family = crate::theme::mono_font();
            v.push(run(
                lead + 5,
                &m,
                if done { t.accent } else { t.muted },
                None,
                false,
            ));
            i = lead + 5;
            if done {
                base = quiet;
                cut = true
            }
        } else if r.starts_with("- ") || r.starts_with("* ") || r.starts_with("+ ") {
            v.push(run(lead + 1, &f, t.accent, None, false));
            i = lead + 1
        } else if r.starts_with("> ") {
            v.push(run(lead + 1, &f, t.accent, None, false));
            i = lead + 1;
            base = t.muted;
            f.style = FontStyle::Italic
        } else if let Some(d) = r
            .find(['.', ')'])
            .filter(|d| *d > 0 && *d < 4 && r[..*d].bytes().all(|b| b.is_ascii_digit()))
        {
            v.push(run(lead + d + 1, &f, t.accent, None, false));
            i = lead + d + 1
        }
    }
    // `code`, **loud**, *soft*, [name](address)
    let mut plain = i;
    let flush = |v: &mut Vec<TextRun>, a: usize, z: usize| {
        if z > a {
            v.push(run(z - a, &f, base, None, cut))
        }
    };
    while i < l.len() {
        let r = &l[i..];
        let pair = |m: &str| {
            r.strip_prefix(m)
                .and_then(|x| x.find(m))
                .filter(|n| *n > 0 && !r[m.len()..].starts_with(' '))
                .map(|n| (m.len(), n))
        };
        let hit = if let Some((m, n)) = pair("`") {
            let mut c = f.clone();
            c.family = crate::theme::mono_font();
            Some((
                m,
                n,
                c,
                mix(t.accent, t.fg, 0.35),
                Some(t.accent.alpha(0.12)),
            ))
        } else if let Some((m, n)) = pair("**") {
            let mut c = f.clone();
            c.weight = FontWeight::BOLD;
            Some((m, n, c, base, None))
        } else if let Some((m, n)) = pair("*").or_else(|| {
            (i == 0 || !l[..i].ends_with(char::is_alphanumeric))
                .then(|| pair("_"))
                .flatten()
        }) {
            let mut c = f.clone();
            c.style = FontStyle::Italic;
            Some((m, n, c, base, None))
        } else {
            None
        };
        if let Some((m, n, c, col, bg)) = hit {
            flush(&mut v, plain, i);
            v.push(run(m, &f, quiet, None, false));
            v.push(run(n, &c, col, bg, cut));
            v.push(run(m, &f, quiet, None, false));
            i += m * 2 + n;
            plain = i;
            continue;
        }
        // [[another note]] or [[a note|by another name]]
        if r.starts_with("[[")
            && let Some(z) = r.find("]]").filter(|z| *z > 2 && !r[2..*z].contains('['))
        {
            flush(&mut v, plain, i);
            let name = r[2..z].rfind('|').map_or(2, |b| b + 3);
            v.push(run(name, &f, quiet, None, false));
            v.push(run(z - name, &f, t.accent, None, cut));
            v.push(run(2, &f, quiet, None, false));
            i += z + 2;
            plain = i;
            continue;
        }
        // #tag, but not #12 and not the middle of a word
        if r.starts_with('#') && l[..i].chars().next_back().is_none_or(char::is_whitespace) {
            let n = r[1..]
                .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '/')))
                .unwrap_or(r.len() - 1);
            if r[1..1 + n].chars().any(|c| !c.is_ascii_digit()) {
                flush(&mut v, plain, i);
                let tag = mix(t.accent, t.fg, 0.2);
                v.push(run(n + 1, &f, tag, Some(t.accent.alpha(0.1)), cut));
                i += n + 1;
                plain = i;
                continue;
            }
        }
        if r.starts_with('[')
            && let Some(m) = r.find("](")
            && let Some(z) = r[m..].find(')')
        {
            flush(&mut v, plain, i);
            v.push(run(1, &f, quiet, None, false));
            v.push(run(m - 1, &f, t.accent, None, cut));
            v.push(run(z + 1, &f, quiet, None, false));
            i += m + z + 1;
            plain = i;
            continue;
        }
        i += r.chars().next().map_or(1, char::len_utf8);
    }
    flush(&mut v, plain, l.len());
    v.retain(|r| r.len > 0);
    (size, high, v)
}

/// what the next line of a list begins with; an empty one ends the list
pub fn goes_on(l: &str) -> Option<Option<String>> {
    let lead = &l[..l.len() - l.trim_start().len()];
    let r = &l[lead.len()..];
    for (m, next) in [
        ("- [ ] ", "- [ ] "),
        ("- [x] ", "- [ ] "),
        ("- ", "- "),
        ("* ", "* "),
        ("> ", "> "),
    ] {
        if let Some(x) = r.strip_prefix(m) {
            return Some((!x.trim().is_empty()).then(|| format!("{lead}{next}")));
        }
    }
    let d = r
        .find(". ")
        .filter(|d| *d > 0 && r[..*d].bytes().all(|b| b.is_ascii_digit()))?;
    let n: u64 = r[..d].parse().ok()?;
    Some((!r[d + 2..].trim().is_empty()).then(|| format!("{lead}{}. ", n + 1)))
}

impl Area {
    pub fn new(text: &str, window: &mut Window, cx: &mut Context<Self>) -> Area {
        let focus = cx.focus_handle();
        let subs = vec![cx.on_blur(&focus, window, |s, _, cx| {
            s.drag = false;
            cx.emit(AreaEvent::Leave);
            cx.notify()
        })];
        let beat = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(560))
                    .await;
                if this
                    .update_in(cx, |s, w, cx| {
                        if s.focus.is_focused(w) && w.is_window_active() {
                            s.blink = !s.blink;
                            cx.notify()
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Area {
            focus,
            text: text.into(),
            sel: 0..0,
            back: false,
            marked: None,
            goal: None,
            rows: vec![],
            bounds: None,
            undo: vec![],
            redo: vec![],
            typed: false,
            drag: false,
            blink: true,
            show: false,
            scroll: ScrollHandle::new(),
            _tasks: vec![beat],
            _subs: subs,
        }
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    /// another text: what was done to the last one is forgotten
    pub fn set(&mut self, t: &str, cx: &mut Context<Self>) {
        self.text = t.into();
        let n = self.sel.end.min(t.len());
        let n = (0..=n).rev().find(|i| t.is_char_boundary(*i)).unwrap_or(0);
        self.sel = n..n;
        self.back = false;
        self.marked = None;
        self.undo.clear();
        self.redo.clear();
        cx.notify()
    }
    pub fn top(&mut self, cx: &mut Context<Self>) {
        self.sel = 0..0;
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify()
    }
    pub fn end(&mut self, cx: &mut Context<Self>) {
        self.go(self.text.len(), false, cx)
    }

    /// the place of writing on the screen
    pub fn caret(&self) -> Option<Bounds<Pixels>> {
        let (p, h) = self.place(self.cursor())?;
        Some(Bounds::new(self.bounds?.origin + p, size(px(2.), h)))
    }
    pub fn picked(&self) -> &str {
        &self.text[self.sel.clone()]
    }
    /// over what is picked, or where one writes
    pub fn insert(&mut self, t: &str, cx: &mut Context<Self>) {
        self.put(self.sel.clone(), t, cx)
    }
    pub fn change(&mut self, r: Range<usize>, t: &str, cx: &mut Context<Self>) {
        self.put(r, t, cx)
    }
    /// all of it anew, and it can be taken back; one writes on at the same place
    pub fn replace(&mut self, t: &str, cx: &mut Context<Self>) {
        if t == self.text {
            return;
        }
        let at = self.cursor();
        self.put(0..self.text.len(), t, cx);
        let at = (0..=at.min(t.len()))
            .rev()
            .find(|i| t.is_char_boundary(*i))
            .unwrap_or(0);
        (self.sel, self.show) = (at..at, false)
    }
    /// to the beginning of a line, counted from 0
    pub fn to_line(&mut self, n: usize, cx: &mut Context<Self>) {
        let at = match n.checked_sub(1) {
            None => 0,
            Some(n) => self
                .text
                .match_indices('\n')
                .nth(n)
                .map_or(self.text.len(), |x| x.0 + 1),
        };
        self.go(at, false, cx)
    }

    pub fn cursor(&self) -> usize {
        if self.back {
            self.sel.start
        } else {
            self.sel.end
        }
    }
    fn go(&mut self, to: usize, select: bool, cx: &mut Context<Self>) {
        (self.blink, self.show, self.typed) = (true, true, false);
        if select {
            let a = if self.back {
                self.sel.end
            } else {
                self.sel.start
            };
            self.back = to < a;
            self.sel = to.min(a)..to.max(a)
        } else {
            self.sel = to..to;
            self.back = false
        }
        cx.notify();
    }
    fn prev(&self, i: usize) -> usize {
        let a = self.text[..i].rfind('\n').map_or(0, |a| a + 1);
        if a == i {
            i.saturating_sub(1)
        } else {
            self.text[a..i]
                .grapheme_indices(true)
                .next_back()
                .map_or(a, |g| a + g.0)
        }
    }
    fn next(&self, i: usize) -> usize {
        self.text[i..]
            .graphemes(true)
            .next()
            .map_or(i, |g| i + g.len())
    }
    fn word_prev(&self, i: usize) -> usize {
        self.text[..i]
            .split_word_bound_indices()
            .rev()
            .find(|(_, w)| w.chars().any(char::is_alphanumeric))
            .map_or(0, |x| x.0)
    }
    fn word_next(&self, i: usize) -> usize {
        self.text[i..]
            .split_word_bound_indices()
            .find(|(_, w)| w.chars().any(char::is_alphanumeric))
            .map_or(self.text.len(), |(k, w)| i + k + w.len())
    }
    fn line(&self, i: usize) -> Range<usize> {
        self.text[..i].rfind('\n').map_or(0, |a| a + 1)
            ..self.text[i..].find('\n').map_or(self.text.len(), |z| i + z)
    }

    fn put(&mut self, r: Range<usize>, t: &str, cx: &mut Context<Self>) {
        // letters one after another are taken back together
        let small = r.is_empty() && t.chars().count() == 1 && t != "\n" && t != " ";
        if !(small && self.typed) {
            self.undo.push((self.text.clone(), self.sel.clone()));
            if self.undo.len() > 300 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.text.replace_range(r.clone(), t);
        let at = r.start + t.len();
        self.sel = at..at;
        (self.back, self.marked, self.blink, self.show, self.goal) =
            (false, None, true, true, None);
        self.typed = small;
        cx.emit(AreaEvent::Changed);
        cx.notify();
    }

    fn row(&self, i: usize) -> Option<&Row> {
        let n = self.rows.partition_point(|r| r.at <= i);
        self.rows.get(n.checked_sub(1)?)
    }
    fn place(&self, i: usize) -> Option<(Point<Pixels>, Pixels)> {
        let r = self.row(i)?;
        let p = r
            .line
            .position_for_index((i - r.at).min(r.line.len()), r.high)?;
        Some((point(p.x, p.y + r.top), r.high))
    }
    /// a place in the text under a point of it
    fn at(&self, p: Point<Pixels>) -> usize {
        let Some(r) = self
            .rows
            .iter()
            .rev()
            .find(|r| r.top <= p.y)
            .or(self.rows.first())
        else {
            return 0;
        };
        let y = (p.y - r.top)
            .max(px(0.))
            .min(r.line.size(r.high).height - px(1.));
        r.at + r
            .line
            .closest_index_for_position(point(p.x.max(px(0.)), y), r.high)
            .unwrap_or_else(|e| e)
            .min(r.line.len())
    }
    fn under(&self, p: Point<Pixels>) -> usize {
        self.bounds.map_or(0, |b| self.at(p - b.origin))
    }

    fn walk(&mut self, down: bool, select: bool, cx: &mut Context<Self>) {
        let c = self.cursor();
        let Some((p, h)) = self.place(c) else { return };
        let x = self.goal.unwrap_or(p.x);
        let end = self
            .rows
            .last()
            .map_or(px(0.), |r| r.top + r.line.size(r.high).height);
        let to = if down {
            let y = p.y + h + px(2.);
            if y >= end {
                self.text.len()
            } else {
                self.at(point(x, y))
            }
        } else if p.y < px(2.) {
            0
        } else {
            self.at(point(x, p.y - px(4.)))
        };
        self.go(to, select, cx);
        self.goal = Some(x);
    }

    fn wrap(&mut self, m: &str, cx: &mut Context<Self>) {
        let r = self.sel.clone();
        let t = format!("{m}{}{m}", &self.text[r.clone()]);
        self.put(r.clone(), &t, cx);
        self.sel = r.start + m.len()..r.end + m.len();
    }

    /// a box to tick, on the line of a place
    pub fn tick(&mut self, i: usize, cx: &mut Context<Self>) -> bool {
        let l = self.line(i);
        let lead = self.text[l.clone()].len() - self.text[l.clone()].trim_start().len();
        let a = l.start + lead;
        let (new, k) = if self.text[a..l.end].starts_with("- [ ]") {
            ("x", 3)
        } else if self.text[a..l.end].starts_with("- [x]")
            || self.text[a..l.end].starts_with("- [X]")
        {
            (" ", 3)
        } else {
            return false;
        };
        if i > a + 5 {
            return false;
        }
        let keep = self.sel.clone();
        self.put(a + k..a + k + 1, new, cx);
        self.sel = keep;
        true
    }

    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let m = e.keystroke.modifiers;
        let (ctrl, shift, c) = (m.control, m.shift, self.cursor());
        if m.alt || m.platform {
            return;
        }
        let k = e.keystroke.key.as_str();
        if !matches!(k, "up" | "down") {
            self.goal = None
        }
        match k {
            "enter" if ctrl => cx.emit(AreaEvent::Follow(c)),
            "enter" => {
                let l = self.line(c);
                match goes_on(&self.text[l.start..c]) {
                    Some(Some(n)) if self.sel.is_empty() => self.put(c..c, &format!("\n{n}"), cx),
                    Some(None) if self.sel.is_empty() => self.put(l.start..c, "", cx),
                    _ => self.put(self.sel.clone(), "\n", cx),
                }
            }
            "tab" => {
                let l = self.line(c);
                if shift {
                    if self.text[l.clone()].starts_with("  ") {
                        let at = c.saturating_sub(2).max(l.start);
                        self.put(l.start..l.start + 2, "", cx);
                        self.sel = at..at
                    }
                } else {
                    self.put(l.start..l.start, "  ", cx);
                    self.sel = c + 2..c + 2
                }
            }
            "up" => self.walk(false, shift, cx),
            "down" => self.walk(true, shift, cx),
            "pageup" | "pagedown" => {
                for _ in 0..16 {
                    self.walk(k == "pagedown", shift, cx)
                }
            }
            "left" => {
                let to = if ctrl {
                    self.word_prev(c)
                } else if !shift && !self.sel.is_empty() {
                    self.sel.start
                } else {
                    self.prev(c)
                };
                self.go(to, shift, cx)
            }
            "right" => {
                let to = if ctrl {
                    self.word_next(c)
                } else if !shift && !self.sel.is_empty() {
                    self.sel.end
                } else {
                    self.next(c)
                };
                self.go(to, shift, cx)
            }
            "home" => {
                let to = if ctrl { 0 } else { self.line(c).start };
                self.go(to, shift, cx)
            }
            "end" => {
                let to = if ctrl {
                    self.text.len()
                } else {
                    self.line(c).end
                };
                self.go(to, shift, cx)
            }
            "backspace" => {
                let r = if !self.sel.is_empty() {
                    self.sel.clone()
                } else if ctrl {
                    self.word_prev(c)..c
                } else {
                    self.prev(c)..c
                };
                if !r.is_empty() {
                    self.put(r, "", cx)
                }
            }
            "delete" => {
                let r = if !self.sel.is_empty() {
                    self.sel.clone()
                } else if ctrl {
                    c..self.word_next(c)
                } else {
                    c..self.next(c)
                };
                if !r.is_empty() {
                    self.put(r, "", cx)
                }
            }
            "a" if ctrl => {
                self.sel = 0..self.text.len();
                self.back = false;
                cx.notify()
            }
            "c" | "x" if ctrl => {
                if !self.sel.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.text[self.sel.clone()].into(),
                    ));
                    if k == "x" {
                        self.put(self.sel.clone(), "", cx)
                    }
                }
            }
            "v" if ctrl => {
                let Some(got) = cx.read_from_clipboard() else {
                    return;
                };
                if let Some(t) = got.text() {
                    self.put(self.sel.clone(), &t.replace("\r\n", "\n"), cx)
                } else if let Some(p) = got.into_entries().find_map(|e| match e {
                    ClipboardEntry::Image(p) => Some(p),
                    _ => None,
                }) {
                    cx.emit(AreaEvent::Picture(p))
                }
            }
            "z" if ctrl && !shift => {
                if let Some(x) = self.undo.pop() {
                    self.redo.push((
                        std::mem::replace(&mut self.text, x.0),
                        std::mem::replace(&mut self.sel, x.1),
                    ));
                    self.typed = false;
                    self.show = true;
                    cx.emit(AreaEvent::Changed);
                    cx.notify()
                }
            }
            "z" | "y" if ctrl => {
                if let Some(x) = self.redo.pop() {
                    self.undo.push((
                        std::mem::replace(&mut self.text, x.0),
                        std::mem::replace(&mut self.sel, x.1),
                    ));
                    self.typed = false;
                    self.show = true;
                    cx.emit(AreaEvent::Changed);
                    cx.notify()
                }
            }
            "b" if ctrl => self.wrap("**", cx),
            "i" if ctrl => self.wrap("*", cx),
            "e" if ctrl => self.wrap("`", cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn to16(&self, i: usize) -> usize {
        self.text[..i].encode_utf16().count()
    }
    fn from16(&self, n: usize) -> usize {
        let mut k = 0;
        for (i, c) in self.text.char_indices() {
            if k >= n {
                return i;
            }
            k += c.len_utf16()
        }
        self.text.len()
    }
}

impl EntityInputHandler for Area {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        a: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let r = self.from16(r.start)..self.from16(r.end);
        a.replace(self.to16(r.start)..self.to16(r.end));
        Some(self.text[r].into())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.to16(self.sel.start)..self.to16(self.sel.end),
            reversed: self.back,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked
            .as_ref()
            .map(|r| self.to16(r.start)..self.to16(r.end))
    }
    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        t: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let r = r
            .map(|r| self.from16(r.start)..self.from16(r.end))
            .or(self.marked.clone())
            .unwrap_or(self.sel.clone());
        self.put(r, t, cx)
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        t: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let r = r
            .map(|r| self.from16(r.start)..self.from16(r.end))
            .or(self.marked.clone())
            .unwrap_or(self.sel.clone());
        let a = r.start;
        self.put(r, t, cx);
        self.marked = (!t.is_empty()).then(|| a..a + t.len());
    }
    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        b: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (p, h) = self.place(self.from16(r.start))?;
        Some(Bounds::new(b.origin + p, size(px(2.), h)))
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.to16(self.under(p)))
    }
}

struct Body(Entity<Area>);

fn shape(text: &str, wide: Pixels, w: &mut Window, cx: &App) -> Vec<Row> {
    let t = cx.global::<Theme>().clone();
    let font = w.text_style().font();
    let (mut v, mut at, mut top) = (vec![], 0, px(0.));
    for l in text.split('\n') {
        let (s, h, runs) = dress(l, &t, &font);
        let high = px(h);
        if let Ok(x) = w.text_system().shape_text(
            SharedString::from(l.to_string()),
            px(s),
            &runs,
            Some(wide),
            None,
        ) && let Some(line) = x.into_iter().next()
        {
            let tall = line.size(high).height;
            v.push(Row {
                at,
                line,
                top,
                high,
            });
            top += tall;
        }
        at += l.len() + 1;
    }
    v
}

impl Element for Body {
    type RequestLayoutState = ();
    type PrepaintState = Vec<Row>;
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        let s = self.0.clone();
        let mut st = Style::default();
        st.size.width = relative(1.).into();
        (
            w.request_measured_layout(st, move |known, room, w, cx| {
                let wide = known.width.unwrap_or(match room.width {
                    AvailableSpace::Definite(x) => x,
                    _ => px(600.),
                });
                let t = s.read(cx).text.clone();
                let tall = shape(&t, wide, w, cx)
                    .last()
                    .map_or(px(25.), |r| r.top + r.line.size(r.high).height);
                size(wide, tall + px(60.))
            }),
            (),
        )
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        b: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) -> Vec<Row> {
        let t = self.0.read(cx).text.clone();
        shape(&t, b.size.width, w, cx)
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        b: Bounds<Pixels>,
        _: &mut (),
        rows: &mut Vec<Row>,
        w: &mut Window,
        cx: &mut App,
    ) {
        let t = cx.global::<Theme>().clone();
        let f = self.0.read(cx).focus.clone();
        w.handle_input(&f, ElementInputHandler::new(b, self.0.clone()), cx);
        let rows = std::mem::take(rows);
        self.0.update(cx, |s, _| {
            s.rows = rows;
            s.bounds = Some(b)
        });
        let s = self.0.read(cx);
        let mask = w.content_mask().bounds;
        let on = f.is_focused(w);
        let mut quads = vec![];
        if !s.sel.is_empty() {
            for r in &s.rows {
                let (a, z) = (s.sel.start.max(r.at), s.sel.end.min(r.at + r.line.len()));
                if a > z || s.sel.end <= r.at && a != z || s.sel.start > r.at + r.line.len() {
                    continue;
                }
                let (Some(p), Some(q)) = (
                    r.line.position_for_index(a - r.at, r.high),
                    r.line.position_for_index(z - r.at, r.high),
                ) else {
                    continue;
                };
                let mut y = p.y;
                while y <= q.y {
                    let x0 = if y == p.y { p.x } else { px(0.) };
                    let x1 = if y == q.y {
                        q.x.max(x0 + px(5.))
                    } else {
                        b.size.width
                    };
                    quads.push(
                        fill(
                            Bounds::from_corners(
                                b.origin + point(x0, y + r.top),
                                b.origin + point(x1, y + r.top + r.high),
                            ),
                            t.accent.alpha(if on { 0.3 } else { 0.16 }),
                        )
                        .corner_radii(px(3.)),
                    );
                    y += r.high
                }
            }
        }
        let caret = (on && s.sel.is_empty() && s.blink && w.is_window_active())
            .then(|| s.place(s.cursor()))
            .flatten()
            .map(|(p, h)| {
                fill(
                    Bounds::new(
                        b.origin + p + point(px(0.), px(3.)),
                        size(px(1.75), h - px(6.)),
                    ),
                    t.accent,
                )
                .corner_radii(px(1.))
            });
        for q in quads {
            w.paint_quad(q)
        }
        // lines can't be copied: they are lent out while they are painted
        let rows = self.0.update(cx, |s, _| std::mem::take(&mut s.rows));
        for r in rows.iter().filter(|r| {
            b.origin.y + r.top < mask.bottom()
                && b.origin.y + r.top + r.line.size(r.high).height > mask.top()
        }) {
            let p = b.origin + point(px(0.), r.top);
            r.line
                .paint_background(p, r.high, TextAlign::Left, None, w, cx)
                .ok();
            r.line.paint(p, r.high, TextAlign::Left, None, w, cx).ok();
        }
        self.0.update(cx, |s, _| s.rows = rows);
        if let Some(c) = caret {
            w.paint_quad(c)
        }
        // the place of writing stays in sight
        self.0.update(cx, |s, cx| {
            if std::mem::take(&mut s.show)
                && let Some((p, h)) = s.place(s.cursor())
            {
                let (o, seen) = (s.scroll.offset(), s.scroll.bounds());
                let y = b.origin.y + p.y;
                let d = if y < seen.top() + px(12.) {
                    seen.top() + px(12.) - y
                } else if y + h > seen.bottom() - px(12.) {
                    seen.bottom() - px(12.) - y - h
                } else {
                    px(0.)
                };
                if d != px(0.) {
                    s.scroll.set_offset(point(o.x, (o.y + d).min(px(0.))));
                    cx.notify()
                }
            }
        });
    }
}

impl Render for Area {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("area")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, w, cx| {
                    w.focus(&s.focus, cx);
                    cx.stop_propagation();
                    let i = s.under(e.position);
                    s.goal = None;
                    if e.modifiers.control && e.click_count == 1 {
                        s.go(i, false, cx);
                        cx.emit(AreaEvent::Follow(i));
                        return;
                    }
                    match e.click_count {
                        1 => {
                            if !e.modifiers.shift && s.tick(i, cx) {
                                return;
                            }
                            s.drag = true;
                            s.go(i, e.modifiers.shift, cx)
                        }
                        2 => {
                            let z = s.word_next(i);
                            let a = s.word_prev(z);
                            s.sel = a.min(i)..z.max(i);
                            s.back = false;
                            cx.notify()
                        }
                        _ => {
                            s.sel = s.line(i);
                            s.back = false;
                            cx.notify()
                        }
                    }
                }),
            )
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                if s.drag {
                    if e.pressed_button.is_none() {
                        s.drag = false
                    } else {
                        let i = s.under(e.position);
                        s.go(i, true, cx)
                    }
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|s, _, _, _| s.drag = false))
            .child(Body(cx.entity()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    #[test]
    fn lists_go_on() {
        assert_eq!(goes_on("  - one"), Some(Some("  - ".into())));
        assert_eq!(goes_on("- [x] done"), Some(Some("- [ ] ".into())));
        assert_eq!(
            (
                goes_on("- "),
                goes_on("9. x"),
                goes_on("text"),
                goes_on("a. b")
            ),
            (Some(None), Some(Some("10. ".into())), None, None)
        );
    }
    #[test]
    fn every_letter_is_dressed() {
        let t = Theme::load();
        for l in [
            "",
            "# Head **x**",
            "- [x] сделано `код` и [имя](http://x)",
            "1. a *b* c_d_e",
            "> слово **",
            "**",
            "``",
            "* [",
            "- [",
            "- [я] x",
            "- [ю",
            "текст _курсив_ [a](b",
            "[[Кит]] и [[a|имя]] [[",
            "[[]] [[|]] #тег/два #12 #",
            "# [[x]] #y",
        ] {
            let (_, _, r) = dress(l, &t, &font("Vela Sans"));
            assert_eq!(r.iter().map(|r| r.len).sum::<usize>(), l.len(), "{l}");
            let mut i = 0;
            for x in r {
                i += x.len;
                assert!(l.is_char_boundary(i), "{l}")
            }
        }
    }
}
