//! how the window is drawn
use coral::kit::*;
use coral::motion::{self, glide, glide_from, key, turn};
use coral::theme::{Theme, mix};
use coral::thumbs::Thumbs;
use gpui::prelude::*;
use gpui::*;

use crate::window::{PARTS, Player, Song, clock, plays, stem};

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

impl Player {
    fn head(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let film = self.film();
        div()
            .h(px(52.))
            .flex_none()
            .w_full()
            .pl(px(18.))
            .pr(px(12.))
            .flex()
            .items_center()
            .gap(px(4.))
            .on_mouse_down(MouseButton::Left, |_, w, cx| {
                cx.stop_propagation();
                w.start_window_move()
            })
            .child(icon(if film { "movie" } else { "music" }, 18., t.accent))
            .child(
                one(if film { self.title() } else { "siren".into() })
                    .ml(px(6.))
                    .text_size(px(14.))
                    .font_weight(FontWeight::BOLD),
            )
            .child(div().flex_1())
            .child(
                round("list", "playlist", 34., self.mem.list, t)
                    .tooltip(tip("list · l"))
                    .on_click(cx.listener(|s, _, _, cx| s.toggle_list(cx))),
            )
            .child(
                round("more", "dots", 34., false, t)
                    .on_click(cx.listener(|s, e: &ClickEvent, w, cx| s.more(e.position(), w, cx))),
            )
            .child(
                round("close", "x", 34., false, t).on_click(cx.listener(|s, _, w, _| s.close(w))),
            )
    }

    /// the line of time: for music it is the song itself
    fn seekbar(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let k = self.seeking.unwrap_or(if self.secs > 0. {
            (self.time / self.secs).clamp(0., 1.) as f32
        } else {
            0.
        });
        let waves = self
            .waves
            .as_ref()
            .filter(|w| Some(&w.0) == self.path.as_ref())
            .map(|w| w.1.clone());
        let grow = waves
            .as_ref()
            .map(|_| glide_from(key(("waves", self.path.as_ref())), 0., 1., 620., 1.2))
            .unwrap_or(0.);
        let hk = key("seek");
        let warm = turn(
            key((hk, "wide")),
            self.seeking.is_some() || self.peek.at.is_some(),
            200.,
            0.,
        );
        let tall = if self.film() { 24. } else { 58. };
        let (set, at) = (self.line.clone(), self.peek.at);
        let marks: Vec<f32> = if self.secs > 0. {
            self.chapters
                .iter()
                .map(|c| (c.0 / self.secs) as f32)
                .filter(|x| *x > 0.003 && *x < 0.997)
                .collect()
        } else {
            vec![]
        };
        let (on, off, soft) = (t.accent, t.fg.alpha(0.2), mix(t.accent, t.fg, 0.35));
        div()
            .id("seek")
            .debug_selector(|| "seek".into())
            .relative()
            .w_full()
            .h(px(tall))
            .cursor_pointer()
            .child(
                canvas(
                    move |b, _, _| set.set(b),
                    move |b, _, w, _| {
                        let (x0, wide, mid) = (
                            f32::from(b.origin.x),
                            f32::from(b.size.width),
                            f32::from(b.center().y),
                        );
                        let mut bar = |x: f32, y: f32, ww: f32, h: f32, r: f32, c: Hsla| {
                            w.paint_quad(
                                fill(
                                    Bounds::new(
                                        point(px(x), px(y)),
                                        size(px(ww.max(0.)), px(h.max(0.))),
                                    ),
                                    c,
                                )
                                .corner_radii(px(r)),
                            )
                        };
                        if let Some(v) = &waves {
                            // as many as there is room for
                            let n = ((wide / 6.) as usize).clamp(20, v.len());
                            let step = wide / n as f32;
                            for i in 0..n {
                                let (a, z) = (
                                    i * v.len() / n,
                                    ((i + 1) * v.len() / n).max(i * v.len() / n + 1),
                                );
                                let h = (v[a..z].iter().copied().fold(0., f32::max)
                                    * grow
                                    * (f32::from(b.size.height) - 6.))
                                    .max(3.);
                                let p = (i as f32 + 0.5) / n as f32;
                                bar(
                                    x0 + i as f32 * step + 1.,
                                    mid - h / 2.,
                                    step - 2.,
                                    h,
                                    2.,
                                    if p <= k {
                                        on
                                    } else if at.is_some_and(|a| p <= a) {
                                        soft.alpha(0.55)
                                    } else {
                                        off
                                    },
                                );
                            }
                            return;
                        }
                        let h = 4. + 3. * warm;
                        bar(x0, mid - h / 2., wide, h, h / 2., off);
                        if let Some(a) = at {
                            bar(x0, mid - h / 2., wide * a, h, h / 2., t_soft(soft))
                        }
                        bar(x0, mid - h / 2., wide * k, h, h / 2., on);
                        for m in &marks {
                            bar(
                                x0 + wide * m - 1.,
                                mid - h / 2.,
                                2.,
                                h,
                                0.,
                                black().alpha(0.65),
                            )
                        }
                        let r = 5. + 3. * warm;
                        bar(x0 + wide * k - r, mid - r, r * 2., r * 2., r, on);
                    },
                )
                .absolute()
                .size_full(),
            )
            .on_hover(cx.listener(|s, h: &bool, _, cx| {
                if !*h && s.seeking.is_none() {
                    s.look(None, cx)
                }
            }))
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                let k = s.part(e.position.x);
                if s.secs > 0. {
                    s.look(Some(k), cx)
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    w.focus(&s.focus, cx);
                    if s.secs > 0. && s.seekable {
                        let k = s.part(e.position.x);
                        s.seeking = Some(k);
                        s.to(k as f64 * s.secs, false);
                        cx.notify()
                    }
                }),
            )
    }

    /// what is at the place under the pointer
    fn peek_view(&self, wide: f32, t: &Theme) -> Option<Div> {
        let k = self.peek.at.or(self.seeking)?;
        let b = self.line.get();
        let at = k as f64 * self.secs;
        let pic = self.peek.made.get(&((k * PARTS) as u32)).cloned().flatten();
        let name = self
            .chapters
            .iter()
            .rev()
            .find(|c| c.0 <= at)
            .map(|c| c.1.clone())
            .filter(|n| !n.is_empty());
        let (w, h) = match &pic {
            Some(i) => {
                let s = i.size(0);
                (192., 192. * s.height.0 as f32 / s.width.0.max(1) as f32)
            }
            None => (if name.is_some() { 150. } else { 64. }, 0.),
        };
        let x = (f32::from(b.origin.x) + f32::from(b.size.width) * k - w / 2.)
            .clamp(8., (wide - w - 8.).max(8.));
        let come = glide_from(key("peek"), 0., 1., 220., 1.2);
        let tall = h + 28. + if name.is_some() { 16. } else { 0. };
        Some(
            div()
                .absolute()
                .left(px(x))
                .top(px(f32::from(b.origin.y) - tall - 8. + (1. - come) * 10.))
                .opacity(come.clamp(0., 1.))
                .child(
                    sheet(t)
                        .w(px(w))
                        .rounded(px(13.))
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .items_center()
                        .children(pic.map(|i| div().w(px(w)).h(px(h)).child(img(i).size_full())))
                        .children(name.map(|n| {
                            one(n)
                                .max_w(px(w - 16.))
                                .pt(px(4.))
                                .text_size(px(11.5))
                                .text_color(t.muted)
                        }))
                        .child(
                            div()
                                .py(px(4.))
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(clock(at)),
                        ),
                ),
        )
    }

    fn loudness(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let k = if self.mute {
            0.
        } else {
            (self.volume / 100.).clamp(0., 1.) as f32
        };
        let shown = glide(key("loud"), k, if self.loudly { 0. } else { 160. }, 0.);
        let set = self.loud.clone();
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(
                round(
                    "mute",
                    if k <= 0. {
                        "volume-off"
                    } else if k < 0.5 {
                        "volume-2"
                    } else {
                        "volume"
                    },
                    34.,
                    false,
                    t,
                )
                .tooltip(tip("silent · m"))
                .on_click(cx.listener(|s, _, _, _| s.m(&["cycle", "mute"]))),
            )
            .child(
                div()
                    .id("volume")
                    .debug_selector(|| "volume".into())
                    .relative()
                    .w(px(84.))
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .child(
                        canvas(move |b, _, _| set.set(b), |_, _, _, _| {})
                            .absolute()
                            .size_full(),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(4.))
                            .rounded_full()
                            .bg(t.fg.alpha(0.2))
                            .child(div().h_full().rounded_full().w(relative(shown)).bg(
                                if self.volume > 100. {
                                    t.danger
                                } else {
                                    t.accent
                                },
                            )),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(84. * shown - 5.))
                            .size(px(11.))
                            .rounded_full()
                            .bg(t.accent),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, e: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            s.loudly = true;
                            s.volume_at(e.position.x, cx)
                        }),
                    ),
            )
    }

    fn play_button(&self, size: f32, t: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = ElementId::from("play");
        let k = key(&id);
        let go = self.paused || self.ended || !self.there();
        let s = motion::squeeze(k);
        // the sign turns into the other one
        let flip = glide(key((k, "flip")), if go { 0. } else { 1. }, 300., 2.);
        let part = (flip - 0.5).abs().min(0.5) * 2.;
        lively(
            div()
                .id(id)
                .debug_selector(|| "play".into())
                .flex_none()
                .size(px(size))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer(),
            k,
        )
        .child(
            div()
                .size(px(size * s.clamp(0.8, 1.06)))
                .rounded_full()
                .bg(mix(t.accent, t.fg, 0.12 * motion::warm(k)))
                .flex()
                .items_center()
                .justify_center()
                .child(icon_as(
                    if flip < 0.5 {
                        "player-play"
                    } else {
                        "player-pause"
                    },
                    size * 0.44,
                    t.accent_fg,
                    0.55 + 0.45 * part,
                    0.,
                )),
        )
        .on_click(cx.listener(|s, _, _, cx| s.toggle(cx)))
    }

    /// everything that is pressed, in the middle what is pressed most
    fn controls(&self, wide: f32, t: &Theme, cx: &mut Context<Self>) -> Div {
        let film = self.film();
        let pale = |d: Stateful<Div>, on: bool| if on { d } else { d.opacity(0.35) };
        let small = wide < 540.;
        let subs = self.tracks.iter().any(|x| x.kind == "sub" && x.on);
        let full = film && !small;
        let side = |d: Div| if small { d.flex_none() } else { d.flex_1() };
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                side(div())
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(t.muted)
                            .child(format!(
                                "{}  /  {}",
                                clock(self.seeking.map_or(self.time, |k| k as f64 * self.secs)),
                                clock(self.secs)
                            )),
                    )
                    .when((self.speed - 1.).abs() > 0.01, |d| {
                        d.child(
                            chip("speed", &format!("× {}", self.speed), true, t)
                                .ml(px(8.))
                                .on_click(cx.listener(|s, _, _, cx| s.pace(1., cx))),
                        )
                    }),
            )
            .when(!small, |d| {
                d.child(
                    round("shuffle", "arrows-shuffle", 34., self.shuffle, t)
                        .tooltip(tip("mixed"))
                        .on_click(cx.listener(|s, _, _, cx| s.mix(cx))),
                )
            })
            .child(
                pale(
                    round("prev", "player-track-prev", 40., false, t),
                    self.there(),
                )
                .tooltip(tip("back · p"))
                .on_click(cx.listener(|s, _, _, cx| s.step(-1, cx))),
            )
            .child(self.play_button(if film { 48. } else { 60. }, t, cx))
            .child(
                pale(
                    round("next", "player-track-next", 40., false, t),
                    self.has_next(),
                )
                .tooltip(tip("next · n"))
                .on_click(cx.listener(|s, _, _, cx| s.step(1, cx))),
            )
            .when(!small, |d| {
                d.child(
                    round(
                        "repeat",
                        if self.mem.repeat == 2 {
                            "repeat-once"
                        } else {
                            "repeat"
                        },
                        34.,
                        self.mem.repeat > 0,
                        t,
                    )
                    .tooltip(tip("repeat · r"))
                    .on_click(cx.listener(|s, _, _, cx| {
                        let n = s.mem.repeat + 1;
                        s.repeat(n, cx)
                    })),
                )
            })
            .child(
                side(div())
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(2.))
                    .when(wide > 480., |d| d.child(self.loudness(t, cx)))
                    .when(full, |d| {
                        d.child(
                            round("words", "badge-cc", 34., subs, t)
                                .tooltip(tip("subtitles · c"))
                                .on_click(cx.listener(|s, _, _, cx| s.next_words(cx))),
                        )
                    })
                    .when(film, |d| {
                        d.child(
                            round("full", "maximize", 34., false, t)
                                .tooltip(tip("whole screen · f"))
                                .on_click(cx.listener(|_, _, w, _| w.toggle_fullscreen())),
                        )
                    }),
            )
    }

    fn list(&self, wide: f32, t: &Theme, cx: &mut Context<Self>) -> Div {
        let (n, th) = (self.queue.len(), t.clone());
        div()
            .w(px(wide))
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(44.))
                    .flex_none()
                    .px(px(16.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::BOLD)
                            .child("list"),
                    )
                    .child(label(&coral::model::plural(n, "file"), t)),
            )
            .child(
                uniform_list(
                    "queue",
                    n,
                    cx.processor(move |s, r: std::ops::Range<usize>, _, cx| {
                        r.map(|i| {
                            let Some(p) = s.queue.get(i).cloned() else {
                                return div().into_any_element();
                            };
                            let t = &th;
                            let on = s.pos == Some(i);
                            let k = key(("song", &p));
                            let (lit, over) = (turn(key((k, "on")), on, 260., 0.), motion::warm(k));
                            let x = s.songs.get(&p).cloned().unwrap_or_else(|| Song {
                                title: stem(&p),
                                ..Song::default()
                            });
                            warmed(div().id(("song", i)), k)
                                .group("song")
                                .h(px(48.))
                                .w(px(wide - 16.))
                                .mx(px(8.))
                                .pl(px(12.))
                                .pr(px(6.))
                                .rounded(px(13.))
                                .flex()
                                .items_center()
                                .gap(px(11.))
                                .cursor_pointer()
                                .bg(mix(faint(t.control, over), t.accent.alpha(0.2), lit))
                                .child(icon_as(
                                    if on {
                                        if s.paused { "player-pause" } else { "volume" }
                                    } else if plays(&p) == Some(true) {
                                        "movie"
                                    } else {
                                        "music"
                                    },
                                    16.,
                                    mix(t.muted, t.accent, lit),
                                    1. + 0.14 * over,
                                    0.,
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            one(x.title)
                                                .text_size(px(13.))
                                                .when(on, |d| d.font_weight(FontWeight::SEMIBOLD)),
                                        )
                                        .when(!x.artist.is_empty(), |d| {
                                            d.child(
                                                one(x.artist)
                                                    .text_size(px(11.5))
                                                    .text_color(t.muted),
                                            )
                                        }),
                                )
                                .when(x.secs > 0., |d| {
                                    d.child(
                                        div()
                                            .flex_none()
                                            .text_size(px(11.5))
                                            .text_color(t.muted)
                                            .child(clock(x.secs)),
                                    )
                                })
                                .child(
                                    round(("out", i), "x", 24., false, t)
                                        .opacity(over)
                                        .on_click(cx.listener(move |s, _, _, cx| {
                                            cx.stop_propagation();
                                            s.m(&["playlist-remove", &i.to_string()])
                                        })),
                                )
                                .on_click(cx.listener(move |s, _, _, cx| s.jump(i, cx)))
                                .into_any_element()
                        })
                        .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.scroll)
                .flex_1()
                .min_h_0()
                .pb(px(8.)),
            )
    }

    fn music(&mut self, wide: f32, high: f32, t: &Theme, cx: &mut Context<Self>) -> Div {
        let pic = self.cover.clone().and_then(|e| Thumbs::get(&e, true, cx));
        if let Some(i) = &pic {
            self.ink(i)
        }
        let side = (high - 330.).min(wide - 80.).clamp(110., 420.);
        // it breathes in when the music plays
        let s = side
            * glide(
                key("cover"),
                if self.paused || self.ended { 0.9 } else { 1. },
                460.,
                1.6,
            );
        let come = glide_from(key(("song-in", self.path.as_ref())), 0., 1., 420., 1.1);
        let (a, b) = (self.artist(), self.album());
        let under = [a, b]
            .into_iter()
            .filter(|x| !x.is_empty())
            .collect::<Vec<_>>()
            .join("  ·  ");
        div()
            .w(px(wide))
            .h_full()
            .px(px(34.))
            .pb(px(22.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(16.))
            .child(
                div()
                    .size(px(side))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(come.clamp(0., 1.))
                    .child(
                        div()
                            .size(px(s))
                            .rounded(px(26.))
                            .shadow(t.shadow())
                            .overflow_hidden()
                            .map(|d| match pic {
                                Some(i) => d.child(
                                    img(i)
                                        .size_full()
                                        .object_fit(ObjectFit::Cover)
                                        .rounded(px(26.)),
                                ),
                                None => d
                                    .bg(t.accent.alpha(0.14))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon("music", s * 0.34, t.accent.alpha(0.8))),
                            }),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(3.))
                    .relative()
                    .top(px((1. - come) * 14.))
                    .opacity(come.clamp(0., 1.))
                    .child(
                        one(self.title())
                            .max_w_full()
                            .text_size(px(20.))
                            .line_height(px(26.))
                            .font_weight(FontWeight::BOLD),
                    )
                    .child(
                        one(if under.is_empty() { " ".into() } else { under })
                            .max_w_full()
                            .text_size(px(13.))
                            .text_color(t.muted),
                    ),
            )
            .child(div().w_full().max_w(px(680.)).child(self.seekbar(t, cx)))
            .child(
                div()
                    .w_full()
                    .max_w(px(680.))
                    .child(self.controls(wide - 68., t, cx)),
            )
    }

    fn empty(&self, t: &Theme) -> Div {
        div()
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
                    .child(icon_as(
                        "player-play",
                        40.,
                        t.accent.alpha(0.85),
                        glide_from(key("empty"), 0.4, 1., 460., 2.),
                        0.,
                    )),
            )
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("drop a film or music here"),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(t.muted)
                    .child("ctrl v opens an address from the clipboard"),
            )
    }

    fn screen(&self, dots: f32) -> Div {
        let b = self.stage.get();
        let (sw, sh) = (f32::from(b.size.width), f32::from(b.size.height));
        let set = self.stage.clone();
        let d = div().absolute().size_full().bg(black()).child(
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
        let (w, h) = self.shape;
        if w < 2. || h < 2. || sw < 2. {
            return d;
        }
        let k = (sw / w).min(sh / h);
        let (w, h) = (w * k, h * k);
        // in dots of the screen, but no more than can be drawn in time
        let least = (dots * w).min(2560.) / w;
        if let Some(m) = &self.mpv {
            m.size(
                (w * least).round() as u32 & !1,
                (h * least).round() as u32 & !1,
            )
        }
        d.children(self.frame.clone().map(|i| {
            div()
                .absolute()
                .left(px((sw - w) / 2.))
                .top(px((sh - h) / 2.))
                .w(px(w))
                .h(px(h))
                .child(img(i).size_full().object_fit(ObjectFit::Fill))
        }))
    }
}

fn t_soft(c: Hsla) -> Hsla {
    c.alpha(0.4)
}

impl Render for Player {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut t = cx.global::<Theme>().clone();
        motion::begin(cx.entity_id().as_u64(), t.speed);
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx)
        }
        let film = self.film();
        let vs = window.viewport_size();
        let (vw, vh) = (f32::from(vs.width), f32::from(vs.height));
        window.set_window_title(&if self.there() {
            self.title()
        } else {
            "siren".into()
        });
        // music is in the colour of its cover, it flows from one into the next
        let own = t.accent;
        let ink = self.tint.filter(|_| !film).map(|c| {
            if t.dark {
                hsla(c.h, c.s, 0.72, 1.)
            } else {
                hsla(c.h, c.s, 0.4, 1.)
            }
        });
        let to = Rgba::from(ink.unwrap_or(own));
        let go = |n: &str, v: f32| glide(key(("ink", n)), v, 700., 0.);
        t.accent = Rgba {
            r: go("r", to.r),
            g: go("g", to.g),
            b: go("b", to.b),
            a: 1.,
        }
        .into();
        if ink.is_some() {
            t.accent_fg = if t.dark {
                mix(t.accent, black(), 0.8)
            } else {
                white()
            }
        }
        let list_w = 300f32.min(vw * 0.45);
        let open = self.mem.list && self.queue.len() > 1 && (film || vw > 700.);
        let list = glide(key("list-part"), if open { 1. } else { 0. }, 340., 0.);
        let body: AnyElement = if film {
            // on the film it is dark, whatever the wallpaper is
            if !t.dark {
                (t.fg, t.muted, t.float, t.control, t.border) = (
                    white(),
                    white().alpha(0.7),
                    hsla(0., 0., 0.1, 0.96),
                    white().alpha(0.14),
                    white().alpha(0.14),
                );
            }
            let k = glide(
                key("bars"),
                if self.shown || self.paused || self.ended {
                    1.
                } else {
                    0.
                },
                280.,
                0.,
            );
            let bar = sheet(&t)
                .bg(t.float.alpha(0.86))
                .w_full()
                .max_w(px(920.))
                .px(px(18.))
                .pt(px(6.))
                .pb(px(12.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(self.seekbar(&t, cx))
                .child(self.controls((vw - 60.).min(884.), &t, cx));
            div()
                .size_full()
                .relative()
                .child(self.screen(window.scale_factor()))
                .child(
                    div()
                        .id("stage")
                        .debug_selector(|| "stage".into())
                        .absolute()
                        .size_full()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|s, e: &MouseDownEvent, w, cx| s.down(e, w, cx)),
                        )
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|s, _, _, cx| {
                                cx.stop_propagation();
                                s.up(true, cx)
                            }),
                        ),
                )
                .when(self.waits, |d| {
                    d.child(
                        div()
                            .absolute()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(sheet(&t).px(px(16.)).py(px(9.)).child("loading…")),
                    )
                })
                .when(k > 0.01, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(-20. * (1. - k)))
                            .left_0()
                            .w_full()
                            .opacity(k)
                            .text_color(white())
                            .bg(linear_gradient(
                                180.,
                                linear_color_stop(black().alpha(0.65), 0.),
                                linear_color_stop(black().alpha(0.), 1.),
                            ))
                            .child(self.head(&t, cx)),
                    )
                    .child(
                        div()
                            .id("bars")
                            .absolute()
                            .bottom(px(16. - 30. * (1. - k)))
                            .left_0()
                            .w_full()
                            .px(px(16.))
                            .flex()
                            .justify_center()
                            .opacity(k)
                            .child(bar.on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|s, _, _, cx| s.up(false, cx)),
                            ))
                            .on_hover(cx.listener(|s, h: &bool, _, _| s.over = *h)),
                    )
                })
                .when(list > 0.01 && k > 0.01, |d| {
                    d.child(
                        div()
                            .absolute()
                            .right(px(16. - (list_w + 30.) * (1. - list)))
                            .top(px(60.))
                            .bottom(px(136.))
                            .opacity(k)
                            .child(
                                sheet(&t)
                                    .bg(t.float.alpha(0.9))
                                    .h_full()
                                    .overflow_hidden()
                                    .child(self.list(list_w, &t, cx)),
                            ),
                    )
                })
                .into_any_element()
        } else if !self.there() {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(self.head(&t, cx))
                .child(div().flex_1().min_h_0().child(self.empty(&t)))
                .into_any_element()
        } else {
            let w = vw - (list_w + 12.) * list;
            let low = t.accent.alpha(if t.dark { 0.3 } else { 0.24 });
            div()
                .size_full()
                .relative()
                .flex()
                .flex_col()
                .child(div().absolute().size_full().bg(linear_gradient(
                    180.,
                    linear_color_stop(low, 0.),
                    linear_color_stop(t.accent.alpha(0.03), 1.),
                )))
                .child(self.head(&t, cx))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .child(self.music(w, vh - 52., &t, cx))
                        .when(list > 0.01, |d| {
                            d.child(
                                div()
                                    .w(px((list_w + 12.) * list))
                                    .h_full()
                                    .pb(px(12.))
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .w(px(list_w))
                                            .h_full()
                                            .rounded(px(20.))
                                            .bg(t.card)
                                            .border_1()
                                            .border_color(t.line)
                                            .overflow_hidden()
                                            .child(self.list(list_w, &t, cx)),
                                    ),
                            )
                        }),
                )
                .into_any_element()
        };
        let toast = self
            .toast
            .as_ref()
            .map(|x| {
                let k = glide_from(
                    key(("toast", x.id)),
                    0.,
                    if x.gone { 0. } else { 1. },
                    if x.gone { 200. } else { 340. },
                    if x.gone { 0. } else { 1.6 },
                );
                div()
                    .absolute()
                    .top(px(66. - (1. - k) * 22.))
                    .left_0()
                    .w_full()
                    .flex()
                    .justify_center()
                    .opacity(k.clamp(0., 1.))
                    .child(
                        sheet(&t)
                            .rounded(px(17.))
                            .px(px(15.))
                            .h(px(40.))
                            .max_w(px(560.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .text_size(px(13.))
                            .child(icon(x.icon, 17., if x.bad { t.danger } else { t.accent }))
                            .child(one(x.text.clone())),
                    )
            })
            .filter(|_| !self.toast.as_ref().is_some_and(|x| x.gone) || motion::live());
        let glow = t.accent.alpha(0.18);
        div()
            .id("player")
            .size_full()
            .relative()
            .bg(if film { black() } else { t.panel })
            .text_color(t.fg)
            .font_family(coral::theme::ui_font())
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(13.))
            .line_height(px(18.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, w, cx| s.moved(e, w, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| s.up(false, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|s, e: &MouseDownEvent, w, cx| {
                    if s.there() {
                        s.more(e.position, w, cx)
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|s, _, _, cx| s.step(-1, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|s, _, _, cx| s.step(1, cx)),
            )
            .on_scroll(cx.listener(|s, e: &ScrollEvent, _, cx| {
                let d = match e.delta {
                    ScrollDelta::Lines(l) => l.y,
                    ScrollDelta::Pixels(p) => f32::from(p.y) / 40.,
                };
                let over = s.mem.list
                    && s.scroll
                        .0
                        .borrow()
                        .base_handle
                        .bounds()
                        .contains(&e.position);
                if d != 0. && s.there() && !over {
                    s.turn_up(d as f64 * 3., cx)
                }
            }))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(glow))
            .on_drop(cx.listener(|s, d: &ExternalPaths, _, cx| {
                s.add(
                    d.paths().iter().map(|p| p.display().to_string()).collect(),
                    cx,
                )
            }))
            .child(body)
            .children(self.peek_view(vw, &t))
            .children(toast)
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
