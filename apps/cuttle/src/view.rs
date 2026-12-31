//! how the window is drawn: the colour and what changes it on the left, what is known about it on the right
use coral::kit::*;
use coral::motion::{glide, key, squeeze, turn, warm};
use coral::theme::{Theme, mix, mono_font};
use coral::win::*;
use gpui::prelude::*;
use gpui::*;

use crate::colour::{Colour, FORMS, LEVELS, MODELS, contrast, kin, ratio};
use crate::window::{Cuttle, paint};

/// as many places for past colours in a row as the left side is wide
const ROW: usize = 8;

fn swatch(id: impl Into<ElementId>, c: Colour, size: f32, on: bool, t: &Theme) -> Stateful<Div> {
    let id = id.into();
    let k = key(&id);
    let name = id.to_string();
    let lit = turn(key((k, "on")), on, 180., 0.).max(warm(k) * 0.6);
    lively(
        div()
            .id(id)
            .debug_selector(move || name)
            .flex_none()
            .size(px(size))
            .p(px(2.5 * lit))
            .rounded(px(size * 0.32))
            .border_1()
            .border_color(mix(t.line, t.accent, lit))
            .cursor_pointer(),
        k,
    )
    .child(
        div()
            .size_full()
            .rounded(px(size * 0.32 - 1. - 1.5 * lit))
            .bg(paint(c)),
    )
}

fn mono(s: impl Into<SharedString>) -> Div {
    one(s).font_family(mono_font())
}

/// quiet words over a part of the page, with what can be done there
fn head(s: &str, t: &Theme) -> Div {
    div()
        .h(px(28.))
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .child(label(s, t))
}

impl Cuttle {
    fn hero(&mut self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        // it flows into the next colour
        let c = paint(self.now);
        let g = Rgba::from(c);
        let at = |n: &str, v: f32| glide(key(("hero", n)), v, 260., 0.);
        let c = Rgba {
            r: at("r", g.r),
            g: at("g", g.g),
            b: at("b", g.b),
            a: 1.,
        };
        let ink = paint(self.now.ink());
        let (name, just) = self.now.name();
        let act = |id: &'static str, ico: &str| {
            let k = key(ElementId::from(id));
            lively(div().id(id).debug_selector(move || id.into()), k)
                .flex_none()
                .size(px(36.))
                .rounded_full()
                .bg(ink.alpha(0.12 + 0.12 * warm(k)))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(icon_as(ico, 18., ink, squeeze(k), 0.))
        };
        div()
            .flex_none()
            .h(px(156.))
            .rounded(px(22.))
            .bg(c)
            .border_1()
            .border_color(t.line)
            .p(px(16.))
            .flex()
            .flex_col()
            .justify_between()
            .text_color(ink)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        one(if just {
                            name.to_string()
                        } else {
                            format!("near {name}")
                        })
                        .flex_1()
                        .text_size(px(12.5))
                        .opacity(0.75),
                    )
                    .child(
                        act("keep", "heart").on_click(cx.listener(|s, _, _, cx| s.keep(None, cx))),
                    )
                    .child(
                        act("copy", "copy")
                            .on_click(cx.listener(|s, _, _, cx| s.copy(s.set.form, cx))),
                    ),
            )
            .child(
                mono(self.now.hex())
                    .text_size(px(34.))
                    .line_height(px(42.))
                    .font_weight(FontWeight::BOLD),
            )
    }

    fn rail(
        &mut self,
        i: usize,
        roll: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let m = self.kept.model;
        let p = &m.parts()[i];
        let (name, top, step, digits) = (p.0, p.1, p.2, p.3);
        let part = (self.parts[i] / top).clamp(0., 1.) as f32;
        let (set, parts) = (self.rails[i].clone(), self.parts);
        let held = turn(key(("rail", i)), self.held == Some(i), 160., 0.);
        // what every place of it would give
        const N: usize = 36;
        let way: Vec<Hsla> = (0..=N)
            .map(|n| {
                let mut v = parts;
                v[i] = top * n as f64 / N as f64;
                paint(m.colour(v))
            })
            .collect();
        let knob = 20. + 3. * held;
        div()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(px(11.5))
                    .text_color(t.muted)
                    .child(name)
                    .child(mono(format!("{:.digits$}", self.parts[i])).text_color(t.fg)),
            )
            .child(
                div()
                    .id(("rail", i))
                    .debug_selector(move || format!("rail-{i}"))
                    .h(px(24.))
                    .relative()
                    .cursor_pointer()
                    .child(
                        canvas(
                            move |b, _, _| set.set(b),
                            move |b, _, w, _| {
                                let (x, y) = (f32::from(b.origin.x), f32::from(b.center().y) - 7.);
                                let step = f32::from(b.size.width) / N as f32;
                                for n in 0..N {
                                    let r = |on| if on { px(7.) } else { px(0.) };
                                    // a little into the next one, or lines are seen between them
                                    let more = if n + 1 < N { 0.6 } else { 0. };
                                    w.paint_quad(
                                        fill(
                                            Bounds::new(
                                                point(px(x + step * n as f32), px(y)),
                                                size(px(step + more), px(14.)),
                                            ),
                                            linear_gradient(
                                                90.,
                                                linear_color_stop(way[n], 0.),
                                                linear_color_stop(way[n + 1], 1.),
                                            ),
                                        )
                                        .corner_radii(
                                            Corners {
                                                top_left: r(n == 0),
                                                bottom_left: r(n == 0),
                                                top_right: r(n + 1 == N),
                                                bottom_right: r(n + 1 == N),
                                            },
                                        ),
                                    )
                                }
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(
                        // its middle goes from ten dots inside one end to ten inside the other
                        div()
                            .absolute()
                            .top_0()
                            .left(px(10.))
                            .right(px(10.))
                            .h_full()
                            .child(
                                div()
                                    .absolute()
                                    .left(relative(part))
                                    .ml(px(-knob / 2.))
                                    .top(px(12. - knob / 2.))
                                    .size(px(knob))
                                    .rounded_full()
                                    .bg(paint(self.now))
                                    .border_3()
                                    .border_color(white())
                                    .shadow(vec![BoxShadow {
                                        color: black().alpha(0.4),
                                        offset: point(px(0.), px(1.)),
                                        blur_radius: px(4.),
                                        spread_radius: px(0.),
                                        inset: false,
                                    }]),
                            ),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            s.held = Some(i);
                            s.drag(e.position.x, cx)
                        }),
                    )
                    // not on a page that is rolled itself
                    .when(roll, |d| {
                        d.on_scroll(cx.listener(move |s, e: &ScrollEvent, _, cx| {
                            let y = match e.delta {
                                ScrollDelta::Lines(l) => l.y as f64,
                                ScrollDelta::Pixels(p) => f64::from(f32::from(p.y)) / 20.,
                            };
                            let far = if e.modifiers.shift { 10. } else { 1. };
                            s.slide(i, s.parts[i] + y * step * far, cx);
                            cx.stop_propagation()
                        }))
                    }),
            )
    }

    fn left(&mut self, wide: bool, t: &Theme, cx: &mut Context<Self>) -> Div {
        let k = key(ElementId::from("pick"));
        let pick = lively(div().id("pick").debug_selector(|| "pick".into()), k)
            .flex_none()
            .h(px(42.))
            .rounded_full()
            .bg(mix(t.accent, t.fg, 0.12 * warm(k)))
            .text_color(t.accent_fg)
            .font_weight(FontWeight::SEMIBOLD)
            .flex()
            .items_center()
            .justify_center()
            .gap(px(9.))
            .cursor_pointer()
            .child(icon_as("color-picker", 18., t.accent_fg, squeeze(k), 0.))
            .child("pick from the screen")
            .on_click(cx.listener(|s, _, _, cx| s.pick(cx)));
        let line = field(t)
            .flex_none()
            .h(px(40.))
            .when(self.odd, |d| d.border_color(t.danger))
            .child(icon("pencil", 15., t.muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_family(mono_font())
                    .child(self.line.clone()),
            )
            .when(self.odd, |d| d.child(icon("alert-triangle", 15., t.danger)));
        let models = MODELS.map(|m| m.1);
        let at = MODELS
            .iter()
            .position(|m| m.0 == self.kept.model)
            .unwrap_or(0);
        let now = self.now.whole();
        let past = self.kept.past.clone();
        let late = div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(past.into_iter().enumerate().map(|(i, c)| {
                swatch(("past", i), c, 33., c == now, t)
                    .on_click(cx.listener(move |s, _, _, cx| s.look_at(c, cx)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                            let m = s.colour_menu(c, None);
                            s.popup(e.position, m, w, cx)
                        }),
                    )
            }));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.hero(t, cx))
            .child(pick)
            .child(line)
            .child(div().flex().justify_center().child(tabs(
                "model",
                &models,
                at,
                72.,
                t,
                cx,
                |s, n, _, cx| s.model(n, cx),
            )))
            .children((0..3).map(|i| self.rail(i, wide, t, cx).into_any_element()))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(head("of late", t).when(!self.kept.past.is_empty(), |d| {
                        d.child(
                            round("forget", "trash", 26., false, t)
                                .on_click(cx.listener(|s, _, _, cx| s.forget(cx))),
                        )
                    }))
                    .child(if self.kept.past.is_empty() {
                        soft("colours you pick, type and copy stay here", t).into_any_element()
                    } else {
                        late.into_any_element()
                    }),
            )
    }

    fn formats(&mut self, t: &Theme, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(7.))
            .children(FORMS.iter().enumerate().map(|(i, (f, n))| {
                let (f, id) = (*f, ElementId::Name(format!("form-{n}").into()));
                let k = key(&id);
                let (over, first) = (warm(k), self.set.form == f);
                let name = id.to_string();
                lively(div().id(id).debug_selector(move || name), k)
                    .h(px(40.))
                    .flex_none()
                    .px(px(14.))
                    .rounded(px(14.))
                    .bg(mix(t.card, t.control, over))
                    .border_1()
                    .border_color(t.line)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_none()
                            .w(px(52.))
                            .text_size(px(12.))
                            .text_color(if first { t.accent } else { t.muted })
                            .child(*n),
                    )
                    .child(mono(self.now.write(f)).flex_1().text_size(px(13.5)))
                    .when(first, |d| d.child(icon("pin", 14., t.accent)))
                    .when(i < 10, |d| d.child(keycap(&((i + 1) % 10).to_string(), t)))
                    .child(icon_as(
                        "copy",
                        15.,
                        mix(t.muted, t.accent, over),
                        squeeze(k),
                        0.,
                    ))
                    .on_click(cx.listener(move |s, _, _, cx| s.copy(f, cx)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                            let m = vec![
                                coral::menu::MenuItem::act("copy", "copy", "", {
                                    move |s: &mut Self, _, cx| s.copy(f, cx)
                                }),
                                coral::menu::MenuItem::check(
                                    "always copy this one",
                                    "pin",
                                    s.set.form == f,
                                    move |s: &mut Self, _, cx| s.first(f, cx),
                                ),
                            ];
                            s.popup(e.position, m, w, cx)
                        }),
                    )
            }))
            .child(div().pt(px(4.)).px(px(4.)).child(soft(
                "A click copies. A right click chooses what c and the copy button take.",
                t,
            )))
    }

    fn palettes(&mut self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let now = self.now.whole();
        let mut own = vec![];
        for (n, p) in self.kept.palettes.clone().into_iter().enumerate() {
            let into = self.kept.into == n;
            let title = if self.naming == Some(n) {
                field(t)
                    .h(px(30.))
                    .flex_1()
                    .child(div().flex_1().min_w_0().child(self.name.clone()))
                    .into_any_element()
            } else {
                div()
                    .id(("into", n))
                    .debug_selector(move || format!("into-{n}"))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .child(one(p.name.clone()).font_weight(FontWeight::SEMIBOLD))
                    .when(into, |d| d.child(icon("heart", 13., t.accent)))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.kept.into = n;
                        s.save();
                        cx.notify()
                    }))
                    .into_any_element()
            };
            own.push(
                card(t)
                    .p(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(title)
                            .child(
                                round(("add", n), "plus", 28., false, t)
                                    .on_click(cx.listener(move |s, _, _, cx| s.keep(Some(n), cx))),
                            )
                            .child(round(("more", n), "dots-vertical", 28., false, t).on_click(
                                cx.listener(move |s, e: &ClickEvent, w, cx| {
                                    let m = s.palette_menu(n);
                                    s.popup(e.position(), m, w, cx)
                                }),
                            )),
                    )
                    .child(if p.colours.is_empty() {
                        soft("nothing in it yet: + takes the colour of now", t).into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.))
                            .children(p.colours.into_iter().enumerate().map(|(i, c)| {
                                let id = ElementId::Name(format!("kept-{n}-{i}").into());
                                swatch(id, c, 38., c == now, t)
                                    .on_click(cx.listener(move |s, _, _, cx| s.look_at(c, cx)))
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                                            let m = s.colour_menu(c, Some(n));
                                            s.popup(e.position, m, w, cx)
                                        }),
                                    )
                            }))
                            .into_any_element()
                    }),
            )
        }
        let kin = kin(self.now).into_iter().enumerate().map(|(n, (name, v))| {
            let all = v.clone();
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(soft(name, t).flex_none().w(px(112.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(px(34.))
                        .rounded(px(11.))
                        .overflow_hidden()
                        .flex()
                        .gap(px(2.))
                        .children(v.into_iter().enumerate().map(|(i, c)| {
                            let id = ElementId::Name(format!("kin-{n}-{i}").into());
                            let k = key(&id);
                            let name = id.to_string();
                            lively(div().id(id).debug_selector(move || name), k)
                                .flex_1()
                                .h_full()
                                .rounded(px(4.))
                                .cursor_pointer()
                                .bg(paint(c))
                                .border_2()
                                .border_color(paint(c.ink()).alpha(0.7 * warm(k)))
                                .on_click(cx.listener(move |s, _, _, cx| s.look_at(c, cx)))
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |s, _, _, cx| {
                                        let (n, _) = s.kept.keep(c, None);
                                        s.save();
                                        s.say(format!("kept in {n}"), "heart", cx)
                                    }),
                                )
                        })),
                )
                .child(
                    round(("family", n), "heart", 28., false, t)
                        .on_click(cx.listener(move |s, _, _, cx| s.family(name, all.clone(), cx))),
                )
        });
        let new = self.naming.is_none().then(|| {
            field(t)
                .flex_none()
                .h(px(40.))
                .child(icon("plus", 15., t.muted))
                .child(div().flex_1().min_w_0().child(self.name.clone()))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .children(own)
            .children(new)
            .child(head("made from this colour", t))
            .children(kin)
    }

    fn contrast(&mut self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let (slot, now) = (self.kept.slot, self.now.whole());
        let mut pair = self.kept.pair;
        pair[slot] = now;
        let [text, back] = pair;
        let much = contrast(text, back);
        let part = |n: usize, name: &'static str| {
            let (c, on) = (pair[n], slot == n);
            let id = ElementId::from(("slot", n));
            let k = key(&id);
            let lit = turn(key((k, "on")), on, 200., 0.);
            lively(div().id(id).debug_selector(move || format!("slot-{n}")), k)
                .flex_1()
                .min_w_0()
                .p(px(10.))
                .rounded(px(18.))
                .bg(mix(t.card, t.control, warm(k)))
                .border_1()
                .border_color(mix(t.line, t.accent, lit))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .flex_none()
                        .size(px(38.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(t.line)
                        .bg(paint(c)),
                )
                .child(
                    div()
                        .min_w_0()
                        .child(label(name, t))
                        .child(mono(c.hex()).font_weight(FontWeight::BOLD)),
                )
        };
        let pairs = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(part(0, "text").on_click(cx.listener(|s, _, _, cx| s.slot(0, cx))))
            .child(
                round("swap", "arrows-exchange", 34., false, t)
                    .on_click(cx.listener(|s, _, _, cx| s.swap(cx))),
            )
            .child(part(1, "background").on_click(cx.listener(|s, _, _, cx| s.slot(1, cx))));
        let ink = paint(text);
        let sample = div()
            .rounded(px(18.))
            .border_1()
            .border_color(t.line)
            .bg(paint(back))
            .p(px(18.))
            .text_color(ink)
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(bold("Colours of the reef", 24.))
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(21.))
                    .child("A cuttlefish changes its colour in less than a second, and sees none of it itself."),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .pt(px(2.))
                    .children(["heart", "star", "bell"].map(|n| icon(n, 20., ink)))
                    .child(
                        div()
                            .ml(px(4.))
                            .px(px(14.))
                            .h(px(30.))
                            .rounded_full()
                            .bg(ink)
                            .text_color(paint(back))
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .flex()
                            .items_center()
                            .child("a button"),
                    ),
            );
        let word = match much {
            x if x >= 7. => "good for everything",
            x if x >= 4.5 => "good for text",
            x if x >= 3. => "for large text and icons only",
            _ => "too little to read",
        };
        let rows = LEVELS.iter().map(|(what, level, want)| {
            let ok = much >= *want;
            div()
                .h(px(34.))
                .flex()
                .items_center()
                .gap(px(10.))
                .child(icon(
                    if ok { "circle-check" } else { "circle-x" },
                    18.,
                    if ok { t.hue(140.) } else { t.danger },
                ))
                .child(div().flex_none().w(px(38.)).flex().child(keycap(level, t)))
                .child(one(*what).flex_1())
                .child(mono(format!("{want} : 1")).text_color(t.muted))
        });
        let verdict = card(t)
            .p(px(16.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(12.))
                    .pb(px(6.))
                    .child(
                        bold(format!("{} : 1", ratio(much)), 30.).debug_selector(|| "ratio".into()),
                    )
                    .child(soft(word, t).pb(px(6.))),
            )
            .children(rows);
        // what is missing can be had by a little more or less light
        let with = pair[1 - slot];
        let near: Vec<_> = [("AA", 4.5), ("AAA", 7.)]
            .into_iter()
            .filter(|w| much < w.1)
            .map(|(n, want)| (n, now.until(with, want)))
            .collect();
        let help = (!near.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(head(
                    [
                        "the nearest text that passes",
                        "the nearest background that passes",
                    ][slot],
                    t,
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.))
                        .children(near.into_iter().map(|(n, c)| {
                            let id = ElementId::Name(format!("until-{n}").into());
                            let k = key(&id);
                            let name = id.to_string();
                            let d = lively(div().id(id).debug_selector(move || name), k)
                                .h(px(44.))
                                .px(px(10.))
                                .rounded(px(14.))
                                .bg(mix(t.card, t.control, warm(k)))
                                .border_1()
                                .border_color(t.line)
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .child(keycap(n, t));
                            match c {
                                Some(c) => d
                                    .cursor_pointer()
                                    .child(
                                        div()
                                            .size(px(24.))
                                            .rounded(px(8.))
                                            .border_1()
                                            .border_color(t.line)
                                            .bg(paint(c)),
                                    )
                                    .child(mono(c.hex()))
                                    .on_click(cx.listener(move |s, _, _, cx| s.chosen(c, cx))),
                                None => d.child(soft("not with this one", t)),
                            }
                        })),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(pairs)
            .child(sample)
            .child(verdict)
            .children(help)
    }
}

impl Render for Cuttle {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = begin(self, window, cx);
        // side by side, or one under the other where there is no room
        let wide = f32::from(window.viewport_size().width) >= 720.;
        let side = 33. * ROW as f32 + 6. * (ROW - 1) as f32;
        let left = self.left(wide, &t, cx);
        let right = match self.kept.page {
            0 => self.formats(&t, cx),
            1 => self.palettes(&t, cx),
            _ => self.contrast(&t, cx),
        };
        let body = if wide {
            div()
                .size_full()
                .flex()
                .child(
                    div()
                        .id("left")
                        .flex_none()
                        .w(px(side + 36.))
                        .h_full()
                        .overflow_y_scroll()
                        .px(px(18.))
                        .pb(px(18.))
                        .child(left),
                )
                .child(
                    div()
                        .id(("right", self.kept.page))
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_y_scroll()
                        .pr(px(18.))
                        .pb(px(18.))
                        .child(right),
                )
                .into_any_element()
        } else {
            div()
                .id("all")
                .size_full()
                .overflow_y_scroll()
                .px(px(16.))
                .pb(px(16.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(18.))
                        .child(left)
                        .child(right),
                )
                .into_any_element()
        };
        let body = div()
            .size_full()
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left) {
                    s.drag(e.position.x, cx)
                } else {
                    s.drop_it(cx)
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|s, _, _, cx| s.drop_it(cx)))
            .child(body);
        let pages = tabs(
            "page",
            &["formats", "palettes", "contrast"],
            self.kept.page,
            88.,
            &t,
            cx,
            |s, n, _, cx| s.turn_to(n, cx),
        );
        let head = Header::Tabs {
            left: vec![],
            tabs: pages,
            right: vec![],
        };
        frame(self, Self::TITLE, head, body, window, &t, cx)
    }
}
