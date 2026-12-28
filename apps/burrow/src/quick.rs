//! the quick look: space on a file
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::*;

use crate::cmd::Cmd;
use crate::files::{Files, conf, off};
use crate::kit::*;
use crate::model::{Item, plural, size_text};
use crate::preview::{self, FPS, Player, Preview, clock};
use crate::theme::Theme;
use crate::thumbs::Thumbs;

pub struct Quick {
    pub item: Item,
    pub what: Option<Preview>,
    pub pages: Vec<Arc<RenderImage>>,
    pub zoom: f32,
    pub shift: Point<Pixels>,
    pub drag: Option<(Point<Pixels>, Point<Pixels>)>,
    pub player: Option<Player>,
    pub frame: Option<Arc<RenderImage>>,
    pub at: f64,
    pub turn: u64,
    pub scroll: UniformListScrollHandle,
    pub opened: u64,
    bar: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
}

impl Files {
    pub fn quick_show(&mut self, e: Item, cx: &mut Context<Self>) {
        let same = self
            .quick
            .as_ref()
            .is_some_and(|q| q.item.path == e.path && q.item.mtime == e.mtime);
        if same {
            return;
        }
        let turn = self.id();
        let opened = self.quick.as_ref().map_or(turn, |q| q.opened);
        if let Some(q) = self.quick.take() {
            Self::quick_drop(q, cx)
        }
        self.quick = Some(Quick {
            item: e.clone(),
            what: None,
            pages: vec![],
            zoom: 1.,
            shift: Point::default(),
            drag: None,
            player: None,
            frame: None,
            at: 0.,
            turn,
            scroll: UniformListScrollHandle::new(),
            opened,
            bar: Default::default(),
        });
        let wave = Self::wave(cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let i = e.clone();
            let v = off(move || preview::build(&i, 2400, &wave)).await;
            let mine = |s: &Files| s.quick.as_ref().is_some_and(|q| q.turn == turn);
            let count = if let Preview::Pages { count } = &v {
                *count
            } else {
                0
            };
            let folder = matches!(v, Preview::Folder { .. });
            let play = matches!(v, Preview::Media { .. });
            if this
                .update(cx, |s, cx| {
                    if !mine(s) {
                        return false;
                    }
                    s.quick.as_mut().unwrap().what = Some(v);
                    if folder && !s.sizes.contains_key(&e.path) {
                        s.weigh(e.path.clone(), cx)
                    }
                    if play {
                        s.quick_play(0., cx)
                    }
                    cx.notify();
                    true
                })
                .unwrap_or(false)
            {
                for n in 1..=count.min(60) {
                    let p = e.path.clone();
                    let Some(i) = off(move || preview::page(&p, n, 1100)).await else {
                        break;
                    };
                    if !this
                        .update(cx, |s, cx| {
                            if !mine(s) {
                                return false;
                            }
                            s.quick.as_mut().unwrap().pages.push(i);
                            cx.notify();
                            true
                        })
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            }
        })
        .detach();
    }

    fn quick_drop(q: Quick, cx: &mut Context<Self>) {
        for i in q.pages.into_iter().chain(q.frame) {
            cx.drop_image(i, None)
        }
        if let Some(
            Preview::Image { img, .. }
            | Preview::Font { img }
            | Preview::Media {
                wave: Some(img), ..
            },
        ) = q.what
        {
            cx.drop_image(img, None)
        }
    }

    pub fn quick_close(&mut self, cx: &mut Context<Self>) {
        if let Some(q) = self.quick.take() {
            Self::quick_drop(q, cx)
        }
        cx.notify()
    }

    fn quick_play(&mut self, from: f64, cx: &mut Context<Self>) {
        let sound = conf(cx).sounds_in_preview;
        let Some(q) = &mut self.quick else { return };
        let Some(Preview::Media { video, w, h, .. }) = &q.what else {
            return;
        };
        let k = (1280. / *w as f32).min(800. / *h as f32).min(1.);
        let size = video.then(|| {
            (
                ((*w as f32 * k) as u32).max(2) & !1,
                ((*h as f32 * k) as u32).max(2) & !1,
            )
        });
        q.player = None;
        q.at = from;
        q.player = Player::start(&q.item.path, from, size, sound);
        let (turn, video) = (q.turn, *video);
        let Some(rx) = q.player.as_ref().map(|p| p.frames.clone()) else {
            return;
        };
        let (w, h) = size.unwrap_or((2, 2));
        cx.spawn(async move |this, cx| {
            let mut n = 0u32;
            while let Ok(b) = rx.recv().await {
                let img = video
                    .then(|| image::RgbaImage::from_raw(w, h, b))
                    .flatten()
                    .map(|b| Arc::new(RenderImage::new(vec![image::Frame::new(b)])));
                n += 1;
                let ok = this.update(cx, |s, cx| {
                    let Some(q) = s.quick.as_mut().filter(|q| q.turn == turn) else {
                        return false;
                    };
                    let Some(p) = q.player.as_mut().filter(|p| p.frames.same_channel(&rx)) else {
                        return false;
                    };
                    p.shown += 1;
                    q.at = p.at();
                    if let Some(i) = img {
                        if let Some(old) = q.frame.replace(i) {
                            cx.drop_image(old, None)
                        }
                        cx.notify()
                    } else if n.is_multiple_of(FPS as u32 / 10) {
                        cx.notify()
                    }
                    true
                });
                if !ok.unwrap_or(false) {
                    return;
                }
            }
            // at the end it waits at the beginning
            this.update(cx, |s, cx| {
                if let Some(q) = s.quick.as_mut().filter(|q| {
                    q.turn == turn
                        && q.player
                            .as_ref()
                            .is_some_and(|p| p.frames.same_channel(&rx))
                }) {
                    q.player = None;
                    q.at = 0.;
                    cx.notify()
                }
            })
            .ok();
        })
        .detach();
    }

    fn quick_toggle(&mut self, cx: &mut Context<Self>) {
        let Some(q) = &mut self.quick else { return };
        match &mut q.player {
            Some(p) => {
                let on = !p.paused;
                p.pause(on)
            }
            None => {
                let at = q.at;
                self.quick_play(at, cx)
            }
        }
        cx.notify();
    }

    fn quick_seek(&mut self, to: f64, cx: &mut Context<Self>) {
        let Some(q) = &self.quick else { return };
        let Some(Preview::Media { secs, .. }) = &q.what else {
            return;
        };
        let to = to.clamp(0., (secs - 0.5).max(0.));
        let paused = q.player.as_ref().is_some_and(|p| p.paused);
        self.quick_play(to, cx);
        if paused {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(350))
                    .await;
                this.update(cx, |s, cx| {
                    if let Some(p) = s.quick.as_mut().and_then(|q| q.player.as_mut()) {
                        p.pause(true)
                    }
                    cx.notify()
                })
                .ok();
            })
            .detach()
        }
    }

    pub fn quick_key(
        &mut self,
        k: &str,
        m: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let media = matches!(
            self.quick.as_ref().and_then(|q| q.what.as_ref()),
            Some(Preview::Media { .. })
        );
        let text = matches!(
            self.quick.as_ref().and_then(|q| q.what.as_ref()),
            Some(Preview::Text { .. } | Preview::Inside { .. })
        );
        match k {
            "escape" | "space" => self.quick_close(cx),
            "enter" => {
                self.quick_close(cx);
                self.run(Cmd::Open, window, cx)
            }
            "k" | "p" if media => self.quick_toggle(cx),
            "left" | "right" if media && (m.control || m.shift) => {
                let at = self.quick.as_ref().map_or(0., |q| q.at);
                self.quick_seek(at + if k == "left" { -5. } else { 5. }, cx)
            }
            "=" | "+" | "-" | "0" => {
                if let Some(q) = &mut self.quick {
                    q.zoom = match k {
                        "-" => (q.zoom / 1.25).max(1.),
                        "0" => 1.,
                        _ => (q.zoom * 1.25).min(12.),
                    };
                    if q.zoom == 1. {
                        q.shift = Point::default()
                    }
                    cx.notify()
                }
            }
            "pagedown" | "pageup" if text => {
                if let Some(q) = &self.quick {
                    let h = q.scroll.0.borrow().base_handle.clone();
                    let y = f32::from(h.offset().y) + if k == "pageup" { 400. } else { -400. };
                    h.set_offset(point(
                        px(0.),
                        px(y.min(0.).max(-f32::from(h.max_offset().y))),
                    ));
                    cx.notify()
                }
            }
            // the arrows walk over the files, the look follows them
            _ => return false,
        }
        true
    }

    pub fn quick_view(
        &mut self,
        window: &Window,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let q = self.quick.as_ref()?;
        let (vw, vh) = (
            f32::from(window.viewport_size().width),
            f32::from(window.viewport_size().height),
        );
        let (mw, mh) = ((vw - 60.).max(260.), (vh - 130.).max(180.));
        let e = q.item.clone();
        let (what, frame, at, turn, zoom, shift) = (
            q.what.clone(),
            q.frame.clone(),
            q.at,
            q.turn,
            q.zoom,
            q.shift,
        );
        let playing = q.player.as_ref().is_some_and(|p| !p.paused);
        let (pages, scroll, bar, opened) =
            (q.pages.clone(), q.scroll.clone(), q.bar.clone(), q.opened);
        let thumb = Thumbs::get(&e, true, cx);
        let fit = |w: f32, h: f32| {
            let k = (mw / w).min(mh / h).min(1.);
            (w * k, h * k)
        };
        let mut about = if e.dir {
            String::new()
        } else {
            size_text(e.size)
        };
        let (w, h, body): (f32, f32, AnyElement) = match &what {
            None => (
                420.,
                300.,
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(picture(&e, 150., thumb, t))
                    .into_any_element(),
            ),
            Some(Preview::Image { img: i, w, h }) => {
                about = format!("{w} × {h}  ·  {about}");
                let (a, b) = fit((*w as f32).max(1.), (*h as f32).max(1.));
                let (a, b) = if a.max(b) < 160. {
                    let k = (160. / a.max(b)).floor().max(1.);
                    (a * k, b * k)
                } else {
                    (a, b)
                };
                (
                    a.max(260.),
                    b,
                    div()
                        .id("pic")
                        .size_full()
                        .relative()
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_scroll(cx.listener(|s, e: &ScrollEvent, _, cx| {
                            let d = match e.delta {
                                ScrollDelta::Lines(l) => l.y,
                                ScrollDelta::Pixels(p) => f32::from(p.y) / 40.,
                            };
                            if let Some(q) = &mut s.quick {
                                q.zoom = (q.zoom * 1.15f32.powf(d)).clamp(1., 12.);
                                if q.zoom == 1. {
                                    q.shift = Point::default()
                                }
                            }
                            cx.stop_propagation();
                            cx.notify()
                        }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|s, e: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                if let Some(q) = &mut s.quick {
                                    if e.click_count == 2 {
                                        q.zoom = if q.zoom > 1. { 1. } else { 2.5 };
                                        q.shift = Point::default()
                                    } else {
                                        q.drag = Some((e.position, q.shift))
                                    }
                                }
                                cx.notify()
                            }),
                        )
                        .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                            if let Some(q) = &mut s.quick
                                && let Some((a, b)) = q.drag
                            {
                                if e.pressed_button.is_none() {
                                    q.drag = None
                                } else if q.zoom > 1. {
                                    q.shift = b + (e.position - a);
                                    cx.notify()
                                }
                            }
                        }))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|s, _, _, _| {
                                if let Some(q) = &mut s.quick {
                                    q.drag = None
                                }
                            }),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px((a.max(260.) - a * zoom) / 2.) + shift.x)
                                .top(px((b - b * zoom) / 2.) + shift.y)
                                .w(px(a * zoom))
                                .h(px(b * zoom))
                                .child(img(i.clone()).id("shown").size_full()),
                        )
                        .into_any_element(),
                )
            }
            Some(Preview::Text { lines, cut }) => {
                about = format!(
                    "{}{}  ·  {about}",
                    plural(lines.len(), "line"),
                    if *cut { " shown" } else { "" }
                );
                let (l, th, me, n) = (lines.clone(), t.clone(), cx.entity(), lines.len());
                let digits = n.to_string().len() as f32 * 8. + 16.;
                (
                    mw.min(900.),
                    mh.min(760.),
                    uniform_list("text", n, move |r, _, cx| {
                        let s = me.read(cx);
                        r.map(|i| {
                            div()
                                .h(px(20.))
                                .flex()
                                .child(
                                    div()
                                        .w(px(digits))
                                        .pr(px(12.))
                                        .flex_none()
                                        .text_right()
                                        .text_color(th.muted.alpha(0.4))
                                        .child((i + 1).to_string()),
                                )
                                .child(s.code_line(&l[i], &th))
                        })
                        .collect::<Vec<_>>()
                    })
                    .track_scroll(&scroll)
                    .size_full()
                    .p(px(12.))
                    .font_family(coral::theme::mono_font())
                    .text_size(px(12.5))
                    .line_height(px(20.))
                    .into_any_element(),
                )
            }
            Some(Preview::Pages { count }) => {
                about = format!("{}  ·  {about}", plural(*count, "page"));
                let w = mw.min(820.);
                (
                    w,
                    mh,
                    div()
                        .id("pages")
                        .size_full()
                        .overflow_y_scroll()
                        .p(px(14.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(12.))
                        .children(pages.iter().map(|p| {
                            let s = p.size(0);
                            let k = (w - 28.) / s.width.0 as f32;
                            div()
                                .flex_none()
                                .w(px(w - 28.))
                                .h(px(s.height.0 as f32 * k))
                                .rounded(px(6.))
                                .overflow_hidden()
                                .child(img(p.clone()).size_full())
                        }))
                        .when(pages.is_empty(), |d| d.child(picture(&e, 150., thumb, t)))
                        .into_any_element(),
                )
            }
            Some(Preview::Folder { items, count }) => {
                let s = self.sizes.get(&e.path).copied();
                about = format!(
                    "{}{}",
                    plural(*count, "item"),
                    s.map(|s| format!(
                        "  ·  {}{} in {}",
                        size_text(s.0),
                        if s.3 { "" } else { "…" },
                        plural(s.1 as usize, "file")
                    ))
                    .unwrap_or_default()
                );
                let v: Vec<AnyElement> = items
                    .iter()
                    .map(|i| {
                        let th = Thumbs::get(i, false, cx);
                        div()
                            .w(px(104.))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(5.))
                            .child(picture(i, 60., th, t))
                            .child(one(i.name.clone()).max_w_full().text_size(px(11.5)))
                            .into_any_element()
                    })
                    .collect();
                (
                    mw.min(720.),
                    mh.min(480.),
                    if v.is_empty() {
                        self.nothing("folder-open", "it is empty here", "", t)
                    } else {
                        div()
                            .id("inside")
                            .size_full()
                            .overflow_y_scroll()
                            .p(px(18.))
                            .flex()
                            .flex_wrap()
                            .gap(px(12.))
                            .children(v)
                            .into_any_element()
                    },
                )
            }
            Some(Preview::Inside { items, count }) => {
                about = format!("{} inside  ·  {about}", plural(*count, "file"));
                let (v, th) = (items.clone(), t.clone());
                (
                    mw.min(640.),
                    mh.min(560.),
                    uniform_list("arc", v.len(), move |r, _, _| {
                        r.map(|i| {
                            div()
                                .h(px(26.))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .text_size(px(12.5))
                                .child(icon("file", 14., th.muted))
                                .child(one(v[i].0.clone()).flex_1())
                                .child(
                                    div()
                                        .flex_none()
                                        .text_color(th.muted)
                                        .text_size(px(11.5))
                                        .child(size_text(v[i].1)),
                                )
                        })
                        .collect::<Vec<_>>()
                    })
                    .track_scroll(&scroll)
                    .size_full()
                    .p(px(12.))
                    .into_any_element(),
                )
            }
            Some(Preview::Font { img: i }) => {
                let s = i.size(0);
                let (a, b) = fit(s.width.0 as f32, s.height.0 as f32);
                (
                    a + 50.,
                    b + 50.,
                    div()
                        .size_full()
                        .p(px(25.))
                        .child(img(i.clone()).size_full().object_fit(ObjectFit::Contain))
                        .into_any_element(),
                )
            }
            Some(Preview::Nothing(s)) => (
                420.,
                300.,
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .items_center()
                    .justify_center()
                    .child(picture(&e, 140., thumb, t))
                    .child(div().text_color(t.muted).child(s.clone()))
                    .into_any_element(),
            ),
            Some(Preview::Media {
                video,
                w,
                h,
                secs,
                about: a,
                wave,
            }) => {
                about = format!("{a}  ·  {about}");
                let secs = *secs;
                let k = (at / secs.max(0.01)).clamp(0., 1.) as f32;
                let set = bar.clone();
                let ctrl =
                    div()
                        .h(px(46.))
                        .px(px(14.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(
                            round(
                                "play",
                                if playing {
                                    "player-pause"
                                } else {
                                    "player-play"
                                },
                                34.,
                                true,
                                t,
                            )
                            .on_click(cx.listener(|s, _, _, cx| s.quick_toggle(cx))),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(t.muted)
                                .child(clock(at)),
                        )
                        .child(
                            div()
                                .id("seek")
                                .flex_1()
                                .h(px(22.))
                                .relative()
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .child(
                                    canvas(move |b, _, _| set.set(b), |_, _, _, _| {})
                                        .absolute()
                                        .size_full(),
                                )
                                .child(div().w_full().h(px(5.)).rounded_full().bg(t.control).child(
                                    div().h_full().rounded_full().bg(t.accent).w(relative(k)),
                                ))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        let b = bar.get();
                                        let k = f32::from(e.position.x - b.origin.x)
                                            / f32::from(b.size.width).max(1.);
                                        s.quick_seek(k as f64 * secs, cx)
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(t.muted)
                                .child(clock(secs)),
                        );
                if *video {
                    let (a, b) = fit(*w as f32, *h as f32);
                    let (a, b) = if a < 480. {
                        let k = (480. / a).min(mh / b);
                        (a * k, b * k)
                    } else {
                        (a, b - 46. * (b + 46. > mh) as u8 as f32)
                    };
                    (
                        a,
                        b + 46.,
                        div()
                            .size_full()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .id("film")
                                    .flex_1()
                                    .min_h_0()
                                    .bg(black())
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(match frame.or(thumb) {
                                        Some(i) => img(i)
                                            .size_full()
                                            .object_fit(ObjectFit::Contain)
                                            .into_any_element(),
                                        None => div().into_any_element(),
                                    })
                                    .on_click(cx.listener(|s, _, _, cx| s.quick_toggle(cx))),
                            )
                            .child(ctrl)
                            .into_any_element(),
                    )
                } else {
                    let ww = mw.min(560.);
                    (
                        ww,
                        350.,
                        div()
                            .size_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(14.))
                            .child(picture(&e, 150., thumb, t))
                            .children(wave.clone().map(|i| {
                                div()
                                    .w(px(ww - 40.))
                                    .h(px(74.))
                                    .relative()
                                    .child(
                                        img(i.clone())
                                            .size_full()
                                            .object_fit(ObjectFit::Fill)
                                            .opacity(0.35),
                                    )
                                    .child(
                                        div()
                                            .absolute()
                                            .top_0()
                                            .left_0()
                                            .h_full()
                                            .w(relative(k))
                                            .overflow_hidden()
                                            .child(
                                                img(i)
                                                    .w(px(ww - 40.))
                                                    .h_full()
                                                    .object_fit(ObjectFit::Fill),
                                            ),
                                    )
                            }))
                            .child(div().w_full().child(ctrl))
                            .into_any_element(),
                    )
                }
            }
        };
        let card = sheet(t)
            .overflow_hidden()
            .w(px(w))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .h(px(46.))
                    .flex_none()
                    .pl(px(18.))
                    .pr(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        one(e.name.clone())
                            .text_size(px(13.5))
                            .font_weight(FontWeight::BOLD),
                    )
                    .child(one(about).flex_1().text_size(px(12.)).text_color(t.muted))
                    .child(
                        round("quick-open", "external-link", 30., false, t)
                            .tooltip(crate::view::tip(Cmd::Open))
                            .on_click(cx.listener(|s, _, w, cx| {
                                s.quick_close(cx);
                                s.run(Cmd::Open, w, cx)
                            })),
                    )
                    .child(
                        round("quick-x", "x", 30., false, t)
                            .on_click(cx.listener(|s, _, _, cx| s.quick_close(cx))),
                    ),
            )
            .child(div().h(px(h)).w_full().overflow_hidden().child(body));
        let _ = turn;
        Some(
            div()
                .id("quick-back")
                .absolute()
                .size_full()
                .occlude()
                .bg(t.bg.alpha(
                    0.5 * crate::motion::glide_from(
                        crate::motion::key("quick-dim"),
                        0.,
                        1.,
                        200.,
                        0.,
                    ),
                ))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| s.quick_close(cx)),
                )
                .child(rise(("quick", opened as usize), card, 360, t))
                .into_any_element(),
        )
    }
}
