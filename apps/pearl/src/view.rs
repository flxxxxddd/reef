//! how the window is drawn
use coral::kit::*;
use coral::model::{date_text, size_text, tilde};
use coral::motion::{self, glide, glide_from, key, turn};
use coral::theme::{Theme, mix};
use coral::thumbs::Thumbs;
use gpui::prelude::*;
use gpui::*;

use crate::edit::{self, Mark, Step, Tool};
use crate::window::{COLORS, Drag, Mode, Photos, WIDTHS};

const TOOLS: [(Tool, &str, &str); 6] = [
    (Tool::Pen, "pencil", "pen"),
    (Tool::Marker, "highlight", "marker"),
    (Tool::Arrow, "arrow-up-right", "arrow"),
    (Tool::Box, "square", "box"),
    (Tool::Oval, "circle", "oval"),
    (Tool::Hide, "eye-off", "hide"),
];
const SHAPES: [(&str, Option<f32>); 7] = [
    ("free", None),
    ("1 : 1", Some(1.)),
    ("4 : 3", Some(4. / 3.)),
    ("3 : 2", Some(1.5)),
    ("16 : 9", Some(16. / 9.)),
    ("9 : 16", Some(9. / 16.)),
    ("3 : 4", Some(0.75)),
];

fn paint(c: [u8; 3]) -> Hsla {
    Rgba {
        r: c[0] as f32 / 255.,
        g: c[1] as f32 / 255.,
        b: c[2] as f32 / 255.,
        a: 1.,
    }
    .into()
}

struct Tip(SharedString);
impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        div()
            .px(px(10.))
            .py(px(5.))
            .rounded(px(10.))
            .bg(t.float)
            .border_1()
            .border_color(t.border)
            .text_color(t.fg)
            .font_family(coral::theme::ui_font())
            .text_size(px(12.))
            .shadow(t.shadow())
            .child(self.0.clone())
    }
}
fn tip(s: &'static str) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |_, cx| cx.new(|_| Tip(s.into())).into()
}

fn draw_mark(m: &Mark, o: Point<Pixels>, k: f32, w: &mut Window) {
    let at = |p: (f32, f32)| point(o.x + px(p.0 * k), o.y + px(p.1 * k));
    if m.tool == Tool::Hide {
        if let (Some(a), Some(b)) = (m.points.first(), m.points.last()) {
            let (a, b) = (at(*a), at(*b));
            w.paint_quad(fill(
                Bounds::from_corners(
                    point(a.x.min(b.x), a.y.min(b.y)),
                    point(a.x.max(b.x), a.y.max(b.y)),
                ),
                black().alpha(0.55),
            ));
        }
        return;
    }
    let mut p = PathBuilder::stroke(px((m.width * k).max(1.)));
    let mut last = None;
    for (a, b) in edit::lines(m) {
        if last != Some(a) {
            p.move_to(at(a))
        }
        // a dot has no length of its own
        p.line_to(if a == b { at((b.0 + 0.5, b.1)) } else { at(b) });
        last = Some(b);
    }
    if last.is_some()
        && let Ok(p) = p.build()
    {
        w.paint_path(
            p,
            paint(m.color).alpha(if m.tool == Tool::Marker { 0.4 } else { 1. }),
        )
    }
}

impl Photos {
    fn bar(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let e = self.item();
        let look = self.mode == Mode::Look;
        let there = self.shot().is_some();
        let pale = |d: Stateful<Div>, on: bool| if on { d } else { d.opacity(0.35) };
        let zoom = (self.fit() * self.zoom * self.dots * 100.).round();
        div()
            .h(px(52.))
            .flex_none()
            .pl(px(18.))
            .pr(px(12.))
            .flex()
            .items_center()
            .gap(px(4.))
            .on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move())
            .child(icon("photo", 18., t.accent))
            .child(
                one(e.map(|e| e.name.clone()).unwrap_or("pearl".into()))
                    .ml(px(6.))
                    .text_size(px(14.))
                    .font_weight(FontWeight::BOLD),
            )
            .when(self.items.len() > 1, |d| {
                d.child(
                    div()
                        .flex_none()
                        .ml(px(8.))
                        .text_size(px(12.))
                        .text_color(t.muted)
                        .child(format!("{} of {}", self.at + 1, self.items.len())),
                )
            })
            .child(div().flex_1())
            .when(!self.steps.is_empty(), |d| {
                d.child(
                    round("undo", "arrow-back-up", 34., false, t)
                        .tooltip(tip("undo · ctrl z"))
                        .on_click(cx.listener(|s, _, w, cx| s.undo(w, cx))),
                )
                .child(
                    button("copy", "save a copy", false, false, t)
                        .on_click(cx.listener(|s, _, w, cx| s.save(false, None, w, cx))),
                )
                .child(
                    button(
                        "save",
                        if self.busy { "saving…" } else { "save" },
                        true,
                        false,
                        t,
                    )
                    .mr(px(8.))
                    .when(self.busy, |d| d.opacity(0.6))
                    .on_click(cx.listener(|s, _, w, cx| s.save(true, None, w, cx))),
                )
            })
            .when(there && look, |d| {
                d.child(
                    chip("zoom", &format!("{zoom:.0} %"), false, t)
                        .tooltip(tip("whole or real size · 0 and 1"))
                        .on_click(cx.listener(|s, _, _, cx| {
                            let z = if s.zoom > 1.01 {
                                1.
                            } else {
                                1. / s.dots / s.fit()
                            };
                            s.zoom_to(z, None, cx)
                        })),
                )
            })
            .child(
                pale(
                    round("turn", "rotate-clockwise", 34., false, t),
                    there && look,
                )
                .tooltip(tip("turn · r"))
                .on_click(cx.listener(|s, _, _, cx| {
                    if s.mode == Mode::Look {
                        s.change(Step::Turn(1), cx)
                    }
                })),
            )
            .child(
                pale(
                    round(
                        "crop",
                        "crop",
                        34.,
                        matches!(self.mode, Mode::Crop { .. }),
                        t,
                    ),
                    there,
                )
                .tooltip(tip("crop · c"))
                .on_click(cx.listener(|s, _, _, cx| {
                    if matches!(s.mode, Mode::Crop { .. }) {
                        s.mode = Mode::Look;
                        cx.notify()
                    } else {
                        s.begin_crop(cx)
                    }
                })),
            )
            .child(
                pale(
                    round("draw", "pencil", 34., self.mode == Mode::Draw, t),
                    there,
                )
                .tooltip(tip("draw · d"))
                .on_click(cx.listener(|s, _, _, cx| s.begin_draw(cx))),
            )
            .child(
                pale(
                    round("export", "download", 34., self.export.is_some(), t),
                    there,
                )
                .tooltip(tip("another format or size · e"))
                .on_click(cx.listener(|s, _, _, cx| s.begin_export(cx))),
            )
            .child(
                round("info", "info-circle", 34., self.mem.info, t)
                    .tooltip(tip("about it · i"))
                    .on_click(cx.listener(|s, _, _, cx| s.toggle_info(cx))),
            )
            .child(
                pale(round("trash", "trash", 34., false, t), e.is_some())
                    .tooltip(tip("to the trash · delete"))
                    .on_click(cx.listener(|s, _, w, cx| s.throw(w, cx))),
            )
            .child(
                round("more", "dots", 34., false, t)
                    .on_click(cx.listener(|s, e: &ClickEvent, w, cx| s.more(e.position(), w, cx))),
            )
            .child(
                round("close", "x", 34., false, t)
                    .on_click(cx.listener(|s, _, w, cx| s.close(w, cx))),
            )
    }

    fn nothing(&self, ico: &str, a: &str, t: &Theme) -> AnyElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .child(
                div()
                    .size(px(84.))
                    .rounded_full()
                    .bg(t.accent.alpha(0.1))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon_as(
                        ico,
                        36.,
                        t.accent.alpha(0.8),
                        glide_from(key(("nothing", a)), 0.4, 1., 460., 2.),
                        0.,
                    )),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(a.to_string()),
            )
            .into_any_element()
    }

    fn stage_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let b = self.stage.get();
        let (sw, sh) = (f32::from(b.size.width), f32::from(b.size.height));
        let set = self.stage.clone();
        let e = self.item().cloned();
        let shown = self.shown();
        let mut d = div()
            .id("stage")
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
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
        let Some(e) = e else {
            return d.child(self.nothing(
                "photo",
                if self.loading {
                    "looking…"
                } else {
                    "no pictures here"
                },
                t,
            ));
        };
        let come = glide_from(key(("come", &e.path)), 0., 1., 340., 0.);
        let slide = (1. - come) * 70. * self.way;
        match shown {
            None => {
                let thumb = Thumbs::get(&e, true, cx);
                d = d.children(thumb.map(|i| {
                    div()
                        .absolute()
                        .size_full()
                        .left(px(slide))
                        .p(px(8.))
                        .opacity(come)
                        .child(img(i).size_full().object_fit(ObjectFit::Contain))
                }));
            }
            Some(None) => {
                d = d.child(self.nothing("alert-triangle", "this picture can't be read", t))
            }
            Some(Some(s)) => {
                let held = matches!(self.drag, Some(Drag::Pan { .. }));
                let ms = if held { 0. } else { 260. };
                let k = glide(key(("scale", &e.path)), self.fit() * self.zoom, ms, 0.);
                let (x, y) = (
                    glide(key(("x", &e.path)), self.shift.0, ms, 0.),
                    glide(key(("y", &e.path)), self.shift.1, ms, 0.),
                );
                let (w, h) = (s.w as f32 * k, s.h as f32 * k);
                let (left, top) = ((sw - w) / 2. + x, (sh - h) / 2. + y);
                let edge = if w < sw && h < sh {
                    10f32.min(w.min(h) / 6.)
                } else {
                    0.
                };
                if sw > 1. {
                    d = d.child(
                        div()
                            .absolute()
                            .left(px(left + slide))
                            .top(px(top))
                            .w(px(w))
                            .h(px(h))
                            .opacity(come)
                            .child(img(s.img.clone()).id("shown").size_full().rounded(px(
                                if matches!(self.mode, Mode::Look) {
                                    edge
                                } else {
                                    0.
                                },
                            ))),
                    )
                }
                let marks: Vec<Mark> = self.wet.iter().chain(&self.live).cloned().collect();
                if !marks.is_empty() {
                    d = d.child(
                        canvas(
                            |_, _, _| {},
                            move |b, _, w, _| {
                                let o = b.origin + point(px(left), px(top));
                                let whole =
                                    Bounds::new(o, size(px(w_of(k, s.w)), px(w_of(k, s.h))))
                                        .intersect(&b);
                                w.with_content_mask(Some(ContentMask { bounds: whole }), |w| {
                                    for m in &marks {
                                        draw_mark(m, o, k, w)
                                    }
                                })
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                }
                if let Mode::Crop {
                    r: [cx0, cy0, cw, ch],
                    ..
                } = self.mode
                {
                    let (fx, fy, fw, fh) = (left + cx0 * k, top + cy0 * k, cw * k, ch * k);
                    let dim = |x: f32, y: f32, w: f32, h: f32| {
                        div()
                            .absolute()
                            .left(px(x))
                            .top(px(y))
                            .w(px(w.max(0.)))
                            .h(px(h.max(0.)))
                            .bg(black().alpha(0.58))
                    };
                    let thin = white().alpha(if matches!(self.drag, Some(Drag::Frame { .. })) {
                        0.4
                    } else {
                        0.18
                    });
                    let mut f = div()
                        .absolute()
                        .left(px(fx))
                        .top(px(fy))
                        .w(px(fw))
                        .h(px(fh))
                        .border_1()
                        .border_color(white().alpha(0.85));
                    for i in 1..3 {
                        let p = i as f32 / 3.;
                        f = f
                            .child(
                                div()
                                    .absolute()
                                    .left(px(fw * p))
                                    .top_0()
                                    .w(px(1.))
                                    .h_full()
                                    .bg(thin),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top(px(fh * p))
                                    .left_0()
                                    .h(px(1.))
                                    .w_full()
                                    .bg(thin),
                            )
                    }
                    d = d
                        .child(dim(left, top, w, fy - top))
                        .child(dim(left, fy + fh, w, top + h - fy - fh))
                        .child(dim(left, fy, fx - left, fh))
                        .child(dim(fx + fw, fy, left + w - fx - fw, fh))
                        .child(f);
                    for gx in [0., 0.5, 1.] {
                        for gy in [0., 0.5, 1.] {
                            if gx != 0.5 || gy != 0.5 {
                                let (w, h) = if gx == 0.5 {
                                    (26., 5.)
                                } else if gy == 0.5 {
                                    (5., 26.)
                                } else {
                                    (13., 13.)
                                };
                                d = d.child(
                                    div()
                                        .absolute()
                                        .left(px(fx + fw * gx - w / 2.))
                                        .top(px(fy + fh * gy - h / 2.))
                                        .w(px(w))
                                        .h(px(h))
                                        .rounded_full()
                                        .bg(white())
                                        .shadow(t.shadow()),
                                );
                            }
                        }
                    }
                }
            }
        }
        let n = self.items.len();
        let side = |id: &'static str, ico: &str, on: bool| {
            div()
                .absolute()
                .top(px(sh / 2. - 22.))
                .when(!on, |d| d.opacity(0.))
                .child(round(id, ico, 44., false, t).bg(t.float.alpha(0.55)))
        };
        if self.mode == Mode::Look && n > 1 {
            if self.at > 0 {
                d = d.child(
                    side("prev", "chevron-left", true)
                        .left(px(14.))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|s, _, w, cx| s.step(-1, w, cx)),
                        ),
                )
            }
            if self.at + 1 < n {
                d = d.child(
                    side("next", "chevron-right", true)
                        .right(px(14.))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|s, _, w, cx| s.step(1, w, cx)),
                        ),
                )
            }
        }
        d.cursor(match (&self.mode, &self.drag) {
            (Mode::Draw, _) => CursorStyle::Crosshair,
            (_, Some(_)) => CursorStyle::ClosedHand,
            (Mode::Look, _) if self.zoom > 1.01 => CursorStyle::OpenHand,
            _ => CursorStyle::Arrow,
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|s, e: &MouseDownEvent, w, cx| s.down(e, w, cx)),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|s, e: &MouseDownEvent, w, cx| {
                if s.mode == Mode::Look {
                    s.more(e.position, w, cx)
                }
            }),
        )
        .on_scroll(cx.listener(|s, e: &ScrollEvent, _, cx| {
            let d = match e.delta {
                ScrollDelta::Lines(l) => l.y,
                ScrollDelta::Pixels(p) => f32::from(p.y) / 40.,
            };
            if d != 0. && !matches!(s.mode, Mode::Crop { .. }) {
                s.zoom_to(s.zoom * 1.2f32.powf(d), Some(e.position), cx)
            }
        }))
        .on_pinch(cx.listener(|s, e: &PinchEvent, _, cx| {
            if !matches!(s.mode, Mode::Crop { .. }) {
                s.zoom_to(s.zoom * (1. + e.delta), Some(e.position), cx)
            }
        }))
    }

    /// the others of the folder, the one that is seen in the middle
    fn strip(&self, wide: f32, t: &Theme, cx: &mut Context<Self>) -> Div {
        const W: f32 = 60.;
        let x = glide(key("strip"), self.at as f32, 340., 0.);
        let room = (wide / 2. / W).ceil() as isize + 1;
        let mid = x.round() as isize;
        let cells: Vec<AnyElement> = (mid - room..=mid + room)
            .filter_map(|i| usize::try_from(i).ok().filter(|i| *i < self.items.len()))
            .map(|i| {
                let e = self.items[i].clone();
                let k = key(("strip", &e.path));
                let on = turn(k, i == self.at, 300., 1.6);
                let s = 44. + 10. * on + 3. * motion::warm(k);
                let thumb = Thumbs::get(&e, false, cx);
                warmed(div().id(("film", i)), k)
                    .absolute()
                    .left(px(wide / 2. + (i as f32 - x) * W - s / 2.))
                    .top(px(34. - s / 2.))
                    .size(px(s))
                    .rounded(px(11.))
                    .overflow_hidden()
                    .cursor_pointer()
                    .bg(t.card)
                    .border_2()
                    .border_color(t.accent.alpha(on.clamp(0., 1.)))
                    .opacity(0.62 + 0.38 * on.clamp(0., 1.))
                    .map(|d| match thumb {
                        Some(i) => d.child(
                            img(i)
                                .size_full()
                                .object_fit(ObjectFit::Cover)
                                .rounded(px(9.)),
                        ),
                        None => d.flex().items_center().justify_center().child(icon(
                            "photo",
                            18.,
                            t.muted.alpha(0.5),
                        )),
                    })
                    .on_click(cx.listener(move |s, _, w, cx| s.go(i, w, cx)))
                    .into_any_element()
            })
            .collect();
        div()
            .relative()
            .flex_none()
            .h(px(72.))
            .w_full()
            .overflow_hidden()
            .children(cells)
    }

    fn tools(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let row = || {
            sheet(t)
                .rounded_full()
                .h(px(52.))
                .px(px(12.))
                .flex()
                .items_center()
                .gap(px(6.))
        };
        let line = || div().w(px(1.)).h(px(22.)).mx(px(4.)).bg(t.line);
        let d = match self.mode {
            Mode::Look => return None,
            Mode::Crop { ratio, r } => row()
                .children(SHAPES.iter().enumerate().map(|(i, (n, v))| {
                    let v = *v;
                    chip(("shape", i), n, ratio == v, t).on_click(cx.listener(
                        move |s, _, _, cx| {
                            if let Some(p) = s.shot()
                                && let Mode::Crop { r, ratio } = &mut s.mode
                            {
                                *ratio = v;
                                if v.is_some() {
                                    *r = edit::whole(v, p.w as f32, p.h as f32)
                                }
                            }
                            cx.notify()
                        },
                    ))
                }))
                .child(line())
                .child(
                    div()
                        .w(px(92.))
                        .text_center()
                        .text_size(px(12.))
                        .text_color(t.muted)
                        .child(format!("{:.0} × {:.0}", r[2], r[3])),
                )
                .child(
                    button("crop-no", "cancel", false, false, t).on_click(cx.listener(
                        |s, _, _, cx| {
                            s.mode = Mode::Look;
                            cx.notify()
                        },
                    )),
                )
                .child(
                    button("crop-yes", "crop", true, false, t)
                        .on_click(cx.listener(|s, _, _, cx| s.take_crop(cx))),
                ),
            Mode::Draw => row()
                .children(TOOLS.iter().map(|(k, i, n)| {
                    let k = *k;
                    round(*n, i, 34., self.tool == k, t)
                        .tooltip(tip(n))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.tool = k;
                            cx.notify()
                        }))
                }))
                .when(self.tool != Tool::Hide, |d| {
                    d.child(line())
                        .children(COLORS.iter().enumerate().map(|(i, c)| {
                            let id = ElementId::from(("ink", i));
                            let k = key(&id);
                            let on = turn(key((k, "on")), self.mem.color == i, 300., 2.);
                            lively(div().id(id), k)
                                .size(px(26.))
                                .rounded_full()
                                .border_2()
                                .border_color(t.fg.alpha(0.8 * on.clamp(0., 1.)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .child(
                                    div()
                                        .size(px((18. - 4. * on) * motion::squeeze(k).min(1.1)))
                                        .rounded_full()
                                        .bg(paint(*c))
                                        .border_1()
                                        .border_color(t.line),
                                )
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.remember(|m| m.color = i);
                                    cx.notify()
                                }))
                        }))
                        .child(line())
                        .children((0..WIDTHS.len()).map(|i| {
                            let id = ElementId::from(("wide", i));
                            let k = key(&id);
                            let on = turn(key((k, "on")), self.mem.width == i, 200., 0.);
                            lively(div().id(id), k)
                                .size(px(30.))
                                .rounded_full()
                                .bg(mix(
                                    faint(t.control, motion::warm(k)),
                                    t.accent.alpha(0.2),
                                    on,
                                ))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .child(
                                    div()
                                        .size(px(5. + 5. * i as f32))
                                        .rounded_full()
                                        .bg(mix(t.muted, t.accent, on)),
                                )
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.remember(|m| m.width = i);
                                    cx.notify()
                                }))
                        }))
                })
                .child(line())
                .child(
                    button("draw-done", "done", true, false, t).on_click(cx.listener(
                        |s, _, _, cx| {
                            s.mode = Mode::Look;
                            cx.notify()
                        },
                    )),
                ),
        };
        let name = if self.mode == Mode::Draw {
            "tools-draw"
        } else {
            "tools-crop"
        };
        Some(
            div()
                .flex_none()
                .h(px(72.))
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .child(rise(name, d, 320, t))
                .into_any_element(),
        )
    }

    fn about(&self, t: &Theme) -> Div {
        let line = |a: &str, b: String| {
            div()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(label(a, t))
                .child(div().text_size(px(13.)).line_clamp(3).child(b))
        };
        let Some(e) = self.item() else { return div() };
        let facts = self
            .facts
            .as_ref()
            .filter(|f| f.0 == e.path)
            .map(|f| f.1.clone())
            .unwrap_or_default();
        div()
            .w(px(236.))
            .h_full()
            .p(px(18.))
            .flex()
            .flex_col()
            .gap(px(13.))
            .overflow_hidden()
            .child(line("name", e.name.clone()))
            .children(self.shot().map(|s| {
                line(
                    "size",
                    format!(
                        "{} × {}  ·  {:.1} mp",
                        s.w,
                        s.h,
                        s.w as f32 * s.h as f32 / 1e6
                    ),
                )
            }))
            .child(line("on the disk", size_text(e.size)))
            .child(line("changed", date_text(e.mtime)))
            .children(facts.into_iter().map(|(a, b)| line(a, b)))
            .child(line(
                "folder",
                e.path.parent().map(tilde).unwrap_or_default(),
            ))
    }
}

fn w_of(k: f32, n: u32) -> f32 {
    n as f32 * k
}

impl Render for Photos {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        motion::begin(cx.entity_id().as_u64(), t.speed);
        self.dots = window.scale_factor();
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx)
        }
        window.set_window_title(
            &self
                .item()
                .map(|e| e.name.clone())
                .unwrap_or("pearl".into()),
        );
        let full = window.is_fullscreen();
        let wide = f32::from(window.viewport_size().width);
        let bare = full && self.mode == Mode::Look;
        let insp = glide(key("info"), if self.mem.info { 236. } else { 0. }, 300., 0.);
        let bar = glide(
            key("bar"),
            if !bare || self.near_top || self.menu.is_some() || !self.steps.is_empty() {
                1.
            } else {
                0.
            },
            240.,
            0.,
        );
        let film = self.mode == Mode::Look && self.mem.strip && self.items.len() > 1 && !full;
        let stage = self.stage_view(&t, cx);
        let head = self.bar(&t, cx);
        let low: AnyElement = match self.tools(&t, cx) {
            Some(d) => d,
            None if film => self.strip(wide, &t, cx).into_any_element(),
            None => div()
                .flex_none()
                .h(px(if full { 0. } else { 10. }))
                .into_any_element(),
        };
        let toast = self.toast.as_ref().map(|x| {
            let k = glide_from(
                key(("toast", x.id)),
                0.,
                if x.gone { 0. } else { 1. },
                if x.gone { 200. } else { 380. },
                if x.gone { 0. } else { 1.6 },
            );
            let act = x.act.clone();
            div()
                .absolute()
                .bottom(px(86. - (1. - k) * 26.))
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .opacity(k.clamp(0., 1.))
                .child(
                    sheet(&t)
                        .rounded(px(17.))
                        .px(px(14.))
                        .h(px(40.))
                        .max_w(px(560.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .text_size(px(13.))
                        .child(icon(x.icon, 16., if x.bad { t.danger } else { t.accent }))
                        .child(one(x.text.clone()))
                        .children(act.map(|(l, f)| {
                            chip("toast-act", l, true, &t).on_click(cx.listener(
                                move |s, _, w, cx| {
                                    s.toast = None;
                                    f(s, w, cx)
                                },
                            ))
                        })),
                )
        });
        let ask = self.ask.is_some().then(|| {
            let d =
                sheet(&t)
                    .w(px(430.))
                    .max_w(relative(0.94))
                    .p(px(22.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::BOLD)
                            .child("keep the changes?"),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(t.muted)
                            .child("Saved over the picture, the old one goes to the trash."),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .justify_end()
                            .gap(px(8.))
                            .pt(px(6.))
                            .child(button("ask-no", "throw away", false, true, &t).on_click(
                                cx.listener(|s, _, w, cx| {
                                    if let Some(a) = s.ask.take() {
                                        s.steps.clear();
                                        s.remake_none(cx);
                                        a(s, w, cx)
                                    }
                                }),
                            ))
                            .child(
                                button("ask-copy", "save a copy", false, false, &t).on_click(
                                    cx.listener(|s, _, w, cx| {
                                        let a = s.ask.take();
                                        s.save(false, a, w, cx)
                                    }),
                                ),
                            )
                            .child(button("ask-yes", "save", true, false, &t).on_click(
                                cx.listener(|s, _, w, cx| {
                                    let a = s.ask.take();
                                    s.save(true, a, w, cx)
                                }),
                            )),
                    );
            div()
                .absolute()
                .size_full()
                .occlude()
                .bg(t.bg.alpha(0.5))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        s.ask = None;
                        cx.notify()
                    }),
                )
                .child(rise(
                    "ask",
                    div()
                        .child(d)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
                    340,
                    &t,
                ))
        });
        let export = self.export.map(|all| {
            let row = |n: &str| div().flex().flex_col().gap(px(7.)).child(label(n, &t));
            let (kind, lossy) = edit::KINDS[self.mem.kind % edit::KINDS.len()];
            let to = self
                .shot()
                .map(|s| (s.w * self.mem.scale / 100, s.h * self.mem.scale / 100));
            let n = self.items.len();
            let mut q = div().flex().gap(px(6.));
            for v in [60u8, 75, 85, 95] {
                q = q.child(
                    chip(
                        ("quality", v as usize),
                        &format!("{v}"),
                        self.mem.quality == v,
                        &t,
                    )
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.mem.quality = v;
                        cx.notify()
                    })),
                )
            }
            let mut z = div().flex().items_center().gap(px(6.));
            for v in [100u32, 75, 50, 25] {
                z = z.child(
                    chip(
                        ("scale", v as usize),
                        &format!("{v} %"),
                        self.mem.scale == v,
                        &t,
                    )
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.mem.scale = v;
                        cx.notify()
                    })),
                )
            }
            let d = sheet(&t)
                .w(px(460.))
                .max_w(relative(0.94))
                .p(px(22.))
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(
                    div()
                        .text_size(px(17.))
                        .font_weight(FontWeight::BOLD)
                        .child("another format"),
                )
                .child(
                    row("format").child(div().flex().flex_wrap().gap(px(6.)).children(
                        edit::KINDS.iter().enumerate().map(|(i, k)| {
                            chip(("kind", i), k.0, self.mem.kind == i, &t).on_click(cx.listener(
                                move |s, _, _, cx| {
                                    s.mem.kind = i;
                                    cx.notify()
                                },
                            ))
                        }),
                    )),
                )
                .when(lossy, |d| d.child(row("quality").child(q)))
                .child(
                    row("size").child(z.children(to.filter(|_| !all).map(|(w, h)| {
                        div()
                            .ml(px(6.))
                            .text_size(px(12.))
                            .text_color(t.muted)
                            .child(format!("{w} × {h}"))
                    }))),
                )
                .when(n > 1, |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div().child(format!("all {n} pictures")).child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(t.muted)
                                        .child(format!("into a new folder “{kind}”")),
                                ),
                            )
                            .child(switch("export-all", all, &t).on_click(cx.listener(
                                move |s, _, _, cx| {
                                    s.export = Some(!all);
                                    cx.notify()
                                },
                            ))),
                    )
                })
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(button("export-no", "cancel", false, false, &t).on_click(
                            cx.listener(|s, _, _, cx| {
                                s.export = None;
                                cx.notify()
                            }),
                        ))
                        .child(
                            button("export-yes", "save", true, false, &t)
                                .on_click(cx.listener(|s, _, _, cx| s.convert(cx))),
                        ),
                );
            div()
                .absolute()
                .size_full()
                .occlude()
                .bg(t.bg.alpha(0.5))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        s.export = None;
                        cx.notify()
                    }),
                )
                .child(rise(
                    "export-sheet",
                    div()
                        .child(d)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
                    340,
                    &t,
                ))
        });
        let work = self.work.as_ref().map(|(k, n, stop)| {
            let stop = stop.clone();
            let part = glide(key("export-part"), *k as f32 / (*n).max(1) as f32, 260., 0.);
            div()
                .absolute()
                .top(px(62.))
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .child(
                    sheet(&t)
                        .rounded(px(17.))
                        .px(px(14.))
                        .h(px(42.))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(icon("download", 16., t.accent))
                        .child(format!("{k} of {n}"))
                        .child(
                            div()
                                .w(px(150.))
                                .h(px(5.))
                                .rounded_full()
                                .bg(t.control)
                                .child(
                                    div()
                                        .h_full()
                                        .rounded_full()
                                        .bg(t.accent)
                                        .w(relative(part.max(0.02))),
                                ),
                        )
                        .child(round("export-stop", "x", 26., false, &t).on_click(
                            move |_, _, _| stop.store(true, std::sync::atomic::Ordering::Relaxed),
                        )),
                )
        });
        div()
            .id("photos")
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(if full { black() } else { t.panel })
            .text_color(t.fg)
            .font_family(coral::theme::ui_font())
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(13.))
            .line_height(px(18.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| s.moved(e, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    if s.drag.is_some() || s.live.is_some() {
                        s.up(cx)
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|s, _, w, cx| s.step(-1, w, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|s, _, w, cx| s.step(1, w, cx)),
            )
            .when(bar > 0.01, |d| {
                d.child(
                    div()
                        .flex_none()
                        .w_full()
                        .h(px(52. * bar))
                        .overflow_hidden()
                        .opacity(bar)
                        .child(head),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(stage)
                    .when(insp > 1., |d| {
                        d.child(
                            div()
                                .flex_none()
                                .w(px(insp))
                                .h_full()
                                .overflow_hidden()
                                .child(self.about(&t)),
                        )
                    }),
            )
            .child(low)
            .children(toast)
            .children(work)
            .children(ask)
            .children(export)
            .children(coral::menu::view(self, window, &t, cx))
            .children(coral::win::edges(window))
            .child(
                canvas(
                    |_, w, _| {
                        if motion::live() {
                            w.request_animation_frame()
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_0(),
            )
    }
}
