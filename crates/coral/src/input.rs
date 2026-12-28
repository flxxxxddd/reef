//! one line of text to type in
use std::ops::Range;

use gpui::*;
use unicode_segmentation::UnicodeSegmentation;

use crate::theme::Theme;

#[derive(Clone, Debug, PartialEq)]
pub enum InputEvent {
    Changed,
    Submit,
    Cancel,
    Up,
    Down,
    Tab(bool),
    Blur,
}

pub struct Input {
    pub focus: FocusHandle,
    text: String,
    pub placeholder: SharedString,
    pub secret: bool,
    sel: Range<usize>,
    back: bool,
    marked: Option<Range<usize>>,
    line: Option<ShapedLine>,
    bounds: Option<Bounds<Pixels>>,
    shift: Pixels,
    drag: bool,
    undo: Vec<(String, Range<usize>)>,
    blink: bool,
    _tasks: Vec<Task<()>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<InputEvent> for Input {}

impl Input {
    pub fn new(
        text: &str,
        placeholder: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Input {
        let focus = cx.focus_handle();
        let subs = vec![
            cx.on_blur(&focus, window, |s, _, cx| {
                s.drag = false;
                cx.emit(InputEvent::Blur);
                cx.notify()
            }),
            cx.on_focus(&focus, window, |s, _, cx| {
                s.blink = true;
                cx.notify()
            }),
        ];
        let beat = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(560))
                    .await;
                let ok = this.update_in(cx, |s, w, cx| {
                    if s.focus.is_focused(w) && w.is_window_active() {
                        s.blink = !s.blink;
                        cx.notify()
                    }
                });
                if ok.is_err() {
                    break;
                }
            }
        });
        Input {
            focus,
            text: text.into(),
            placeholder: placeholder.to_string().into(),
            secret: false,
            sel: text.len()..text.len(),
            back: false,
            marked: None,
            line: None,
            bounds: None,
            shift: px(0.),
            drag: false,
            undo: vec![],
            blink: true,
            _tasks: vec![beat],
            _subs: subs,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set(&mut self, t: &str, cx: &mut Context<Self>) {
        self.text = t.into();
        self.sel = t.len()..t.len();
        self.marked = None;
        cx.notify();
    }

    pub fn select(&mut self, r: Range<usize>, cx: &mut Context<Self>) {
        self.sel = r;
        self.back = false;
        cx.notify()
    }

    /// typed anywhere else, continued here
    pub fn push(&mut self, t: &str, cx: &mut Context<Self>) {
        let mut n = self.text.clone();
        n.push_str(t);
        self.set(&n, cx);
        cx.emit(InputEvent::Changed);
    }

    fn cursor(&self) -> usize {
        if self.back {
            self.sel.start
        } else {
            self.sel.end
        }
    }

    fn go(&mut self, to: usize, select: bool, cx: &mut Context<Self>) {
        self.blink = true;
        if select {
            let anchor = if self.back {
                self.sel.end
            } else {
                self.sel.start
            };
            self.back = to < anchor;
            self.sel = to.min(anchor)..to.max(anchor);
        } else {
            self.sel = to..to;
            self.back = false
        }
        cx.notify();
    }

    fn prev(&self, i: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .rev()
            .find_map(|(k, _)| (k < i).then_some(k))
            .unwrap_or(0)
    }
    fn next(&self, i: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .find_map(|(k, _)| (k > i).then_some(k))
            .unwrap_or(self.text.len())
    }
    fn word_prev(&self, i: usize) -> usize {
        self.text
            .split_word_bound_indices()
            .rev()
            .find_map(|(k, w)| (k < i && w.chars().any(char::is_alphanumeric)).then_some(k))
            .unwrap_or(0)
    }
    fn word_next(&self, i: usize) -> usize {
        self.text
            .split_word_bound_indices()
            .find_map(|(k, w)| {
                (k + w.len() > i && w.chars().any(char::is_alphanumeric)).then_some(k + w.len())
            })
            .unwrap_or(self.text.len())
    }

    fn put(&mut self, r: Range<usize>, t: &str, cx: &mut Context<Self>) {
        self.undo.push((self.text.clone(), self.sel.clone()));
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.text.replace_range(r.clone(), t);
        let at = r.start + t.len();
        self.sel = at..at;
        self.back = false;
        self.marked = None;
        self.blink = true;
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let m = e.keystroke.modifiers;
        let (ctrl, shift) = (m.control, m.shift);
        if m.alt || m.platform {
            return;
        }
        let c = self.cursor();
        match e.keystroke.key.as_str() {
            "enter" => cx.emit(InputEvent::Submit),
            "escape" => cx.emit(InputEvent::Cancel),
            "up" => cx.emit(InputEvent::Up),
            "down" => cx.emit(InputEvent::Down),
            "tab" => cx.emit(InputEvent::Tab(shift)),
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
            "home" => self.go(0, shift, cx),
            "end" => self.go(self.text.len(), shift, cx),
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
            "c" | "x" if ctrl && !self.secret => {
                if !self.sel.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.text[self.sel.clone()].into(),
                    ));
                    if e.keystroke.key == "x" {
                        self.put(self.sel.clone(), "", cx)
                    }
                }
            }
            "v" if ctrl => {
                if let Some(t) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    self.put(self.sel.clone(), &t.replace(['\n', '\r'], " "), cx)
                }
            }
            "z" if ctrl => {
                if let Some((t, s)) = self.undo.pop() {
                    self.text = t;
                    self.sel = s;
                    cx.emit(InputEvent::Changed);
                    cx.notify()
                }
            }
            "w" if ctrl => {
                let r = self.word_prev(c)..c;
                self.put(r, "", cx)
            }
            "u" if ctrl => self.put(0..c, "", cx),
            // plain letters go on to the text system, the rest to the window
            _ => return,
        }
        cx.stop_propagation();
    }

    fn index(&self, p: Point<Pixels>) -> usize {
        let (Some(b), Some(l)) = (&self.bounds, &self.line) else {
            return 0;
        };
        let i = l.closest_index_for_x(p.x - b.left() + self.shift);
        if self.secret {
            self.text
                .char_indices()
                .nth(i / '•'.len_utf8())
                .map_or(self.text.len(), |x| x.0)
        } else {
            i.min(self.text.len())
        }
    }

    fn shown(&self, i: usize) -> usize {
        if self.secret {
            self.text[..i].chars().count() * '•'.len_utf8()
        } else {
            i
        }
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

impl EntityInputHandler for Input {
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
        self.put(r, t, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        t: &str,
        s: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let r = r
            .map(|r| self.from16(r.start)..self.from16(r.end))
            .or(self.marked.clone())
            .unwrap_or(self.sel.clone());
        self.text.replace_range(r.clone(), t);
        self.marked = (!t.is_empty()).then(|| r.start..r.start + t.len());
        let at = s.map_or(r.start + t.len(), |s| {
            self.from16(self.to16(r.start) + s.end)
        });
        self.sel = at..at;
        cx.emit(InputEvent::Changed);
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        b: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let l = self.line.as_ref()?;
        let x = |i: usize| b.left() + l.x_for_index(self.shown(self.from16(i))) - self.shift;
        Some(Bounds::from_corners(
            point(x(r.start), b.top()),
            point(x(r.end), b.bottom()),
        ))
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.to16(self.index(p)))
    }
}

struct Line(Entity<Input>);
struct Shaped {
    line: ShapedLine,
    cursor: Option<PaintQuad>,
    sel: Option<PaintQuad>,
    shift: Pixels,
}

impl Element for Line {
    type RequestLayoutState = ();
    type PrepaintState = Shaped;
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
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut s = Style::default();
        s.size.width = relative(1.).into();
        s.size.height = w.line_height().into();
        (w.request_layout(s, [], cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        b: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) -> Shaped {
        let t = cx.global::<Theme>().clone();
        let s = self.0.read(cx);
        let style = w.text_style();
        let empty = s.text.is_empty();
        let shown: SharedString = if empty {
            s.placeholder.clone()
        } else if s.secret {
            "•".repeat(s.text.chars().count()).into()
        } else {
            s.text.clone().into()
        };
        let color = if empty {
            t.muted.alpha(0.6)
        } else {
            style.color
        };
        let run = |n: usize, u: bool| TextRun {
            len: n,
            font: style.font(),
            color,
            background_color: None,
            underline: u.then(|| UnderlineStyle {
                color: Some(color),
                thickness: px(1.),
                wavy: false,
            }),
            strikethrough: None,
        };
        let runs: Vec<TextRun> = match &s.marked {
            Some(m) if !empty && !s.secret => [
                run(m.start, false),
                run(m.len(), true),
                run(shown.len() - m.end, false),
            ]
            .into_iter()
            .filter(|r| r.len > 0)
            .collect(),
            _ => vec![run(shown.len(), false)],
        };
        let size = style.font_size.to_pixels(w.rem_size());
        let line = w.text_system().shape_line(shown, size, &runs, None);
        let at = |i: usize| {
            if empty {
                px(0.)
            } else {
                line.x_for_index(s.shown(i))
            }
        };
        // the cursor stays in sight
        let (c, wide) = (at(s.cursor()), b.size.width - px(2.));
        let mut shift = s.shift;
        if c < shift {
            shift = c
        }
        if c - shift > wide {
            shift = c - wide
        }
        shift = shift.min((line.width() - wide).max(px(0.)));
        let x = |i: usize| b.left() + at(i) - shift;
        let focused = s.focus.is_focused(w);
        let sel = (!s.sel.is_empty() && focused).then(|| {
            fill(
                Bounds::from_corners(
                    point(x(s.sel.start).max(b.left()), b.top()),
                    point(x(s.sel.end).min(b.right()), b.bottom()),
                ),
                t.accent.alpha(0.32),
            )
            .corner_radii(px(4.))
        });
        let cursor = (s.sel.is_empty() && focused && s.blink && w.is_window_active()).then(|| {
            fill(
                Bounds::new(
                    point(x(s.cursor()), b.top() + px(1.)),
                    gpui::size(px(1.75), b.size.height - px(2.)),
                ),
                t.accent,
            )
            .corner_radii(px(1.))
        });
        Shaped {
            line,
            cursor,
            sel,
            shift,
        }
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        b: Bounds<Pixels>,
        _: &mut (),
        p: &mut Shaped,
        w: &mut Window,
        cx: &mut App,
    ) {
        let f = self.0.read(cx).focus.clone();
        w.handle_input(&f, ElementInputHandler::new(b, self.0.clone()), cx);
        w.with_content_mask(Some(ContentMask { bounds: b }), |w| {
            if let Some(s) = p.sel.take() {
                w.paint_quad(s)
            }
            p.line
                .paint(
                    point(b.left() - p.shift, b.top()),
                    w.line_height(),
                    TextAlign::Left,
                    None,
                    w,
                    cx,
                )
                .ok();
            if let Some(c) = p.cursor.take() {
                w.paint_quad(c)
            }
        });
        self.0.update(cx, |s, _| {
            s.line = Some(p.line.clone());
            s.bounds = Some(b);
            s.shift = p.shift
        });
    }
}

impl Render for Input {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, w, cx| {
                    w.focus(&s.focus, cx);
                    let i = s.index(e.position);
                    match e.click_count {
                        1 => {
                            s.drag = true;
                            s.go(i, e.modifiers.shift, cx)
                        }
                        2 => {
                            let (a, b) = (s.word_prev(s.next(i)), s.word_next(i));
                            s.sel = a..b.max(a);
                            s.back = false;
                            cx.notify()
                        }
                        _ => {
                            s.sel = 0..s.text.len();
                            s.back = false;
                            cx.notify()
                        }
                    }
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(|s, _, _, _| s.drag = false))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|s, _, _, _| s.drag = false))
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                if s.drag {
                    let i = s.index(e.position);
                    s.go(i, true, cx)
                }
            }))
            .child(Line(cx.entity()))
    }
}
