//! the screen stands still, a glass goes with the pointer, and a click takes the dot under it.
//! The colour comes from what was copied from the compositor, never from what is drawn here
use std::sync::Arc;

use coral::kit::*;
use coral::motion;
use coral::theme::{Theme, follow, mix, mono_font, ui_font};
use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
use gpui::prelude::*;
use gpui::*;
use uuid::Uuid;

use crate::colour::Colour;
use crate::portal;
use crate::screen::{Shot, shots};
use crate::window::paint;

/// a colour somebody chose, and whether they want one more
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Took {
    pub colour: Colour,
    pub more: bool,
}

/// how many dots there are from one side of the glass to the other
const GLASS: [usize; 5] = [9, 13, 17, 23, 31];
const WIDE: f32 = 184.;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    screen: usize,
    x: usize,
    y: usize,
    /// moved there by keys, the pointer is somewhere else
    by_keys: bool,
}

/// what all screens share
pub struct Hunt {
    shots: Vec<Arc<Shot>>,
    spot: Option<Spot>,
    near: usize,
    taken: usize,
    over: bool,
    tx: async_channel::Sender<Took>,
}

impl Hunt {
    pub fn new(shots: Vec<Shot>, tx: async_channel::Sender<Took>) -> Hunt {
        Hunt {
            shots: shots.into_iter().map(Arc::new).collect(),
            spot: None,
            near: 1,
            taken: 0,
            over: false,
            tx,
        }
    }
    fn colour(&self) -> Option<Colour> {
        let s = self.spot?;
        Some(self.shots[s.screen].at(s.x, s.y)?.into())
    }
    fn take(&mut self, more: bool, cx: &mut Context<Self>) {
        let Some(colour) = self.colour() else { return };
        self.tx.try_send(Took { colour, more }).ok();
        self.taken += 1;
        self.over = !more;
        cx.notify()
    }
    fn stop(&mut self, cx: &mut Context<Self>) {
        self.over = true;
        cx.notify()
    }
    fn step(&mut self, x: isize, y: isize, cx: &mut Context<Self>) {
        let Some(s) = &mut self.spot else { return };
        let shot = &self.shots[s.screen];
        let to = |a: usize, d: isize, n: usize| a.saturating_add_signed(d).min(n - 1);
        (s.x, s.y) = (to(s.x, x, shot.wide), to(s.y, y, shot.high));
        s.by_keys = true;
        cx.notify()
    }
    fn closer(&mut self, by: isize, cx: &mut Context<Self>) {
        self.near = self.near.saturating_add_signed(-by).min(GLASS.len() - 1);
        cx.notify()
    }
}

/// what the glass shows: dots around one of them as squares of `cell`, with fine lines between
pub fn glass(s: &Shot, x: usize, y: usize, dots: usize, cell: usize) -> image::RgbaImage {
    let (wide, half) = (dots * cell, (dots / 2) as isize);
    let line = cell >= 8;
    let mut v = Vec::with_capacity(wide * wide * 4);
    for py in 0..wide {
        for px in 0..wide {
            let at = |a: usize, p: usize| {
                usize::try_from(a as isize + (p / cell) as isize - half).unwrap_or(usize::MAX)
            };
            let c = s.at(at(x, px), at(y, py)).unwrap_or([24, 24, 28]);
            // lighter on dark, darker on light: the lines are seen everywhere and hide nothing
            let edge = line && (px % cell == 0 || py % cell == 0);
            let to = if c.iter().map(|c| *c as u32).sum::<u32>() > 382 {
                0.
            } else {
                255.
            };
            let c = c.map(|c| {
                if edge {
                    (c as f32 + (to - c as f32) * 0.12) as u8
                } else {
                    c
                }
            });
            v.extend([c[2], c[1], c[0], 255])
        }
    }
    image::RgbaImage::from_raw(wide as u32, wide as u32, v).unwrap()
}

/// one screen of the hunt
pub struct Pane {
    hunt: Entity<Hunt>,
    screen: usize,
    still: Arc<RenderImage>,
    lens: Option<(Spot, usize, usize, Arc<RenderImage>)>,
    focus: FocusHandle,
    pressed: bool,
    rolled: f32,
    _subs: [Subscription; 3],
}

/// words over the screen. The mouse goes through them: what is below can be taken too
fn plate(t: &Theme) -> Div {
    div()
        .bg(t.float)
        .border_1()
        .border_color(t.border)
        .shadow(t.shadow())
        .text_color(t.fg)
        .rounded_full()
        .h(px(38.))
        .flex()
        .items_center()
}

fn picture(i: image::RgbaImage) -> Arc<RenderImage> {
    Arc::new(RenderImage::new(vec![image::Frame::new(i)]))
}

impl Pane {
    pub fn new(
        hunt: Entity<Hunt>,
        screen: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Pane {
        let s = hunt.read(cx).shots[screen].clone();
        let still = image::RgbaImage::from_raw(s.wide as u32, s.high as u32, s.dots.clone());
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Pane {
            still: picture(still.unwrap_or_default()),
            screen,
            lens: None,
            focus,
            pressed: false,
            rolled: 0.,
            _subs: [
                cx.observe_in(&hunt, window, |_, h, w, cx| {
                    if h.read(cx).over {
                        w.remove_window()
                    } else {
                        cx.notify()
                    }
                }),
                // light or dark is often known only after the first window is there
                cx.observe_global::<Theme>(|_, cx| cx.notify()),
                follow(window, cx),
            ],
            hunt,
        }
    }

    /// dots of the screen for one of the window
    fn scale(&self, window: &Window, cx: &App) -> f32 {
        let wide = f32::from(window.viewport_size().width).max(1.);
        self.hunt.read(cx).shots[self.screen].wide as f32 / wide
    }

    fn moved(&mut self, p: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let (k, screen) = (self.scale(window, cx), self.screen);
        self.hunt.update(cx, |h, cx| {
            let s = &h.shots[screen];
            let dot = |v: Pixels, n: usize| ((f32::from(v) * k).max(0.) as usize).min(n - 1);
            h.spot = Some(Spot {
                screen,
                x: dot(p.x, s.wide),
                y: dot(p.y, s.high),
                by_keys: false,
            });
            cx.notify()
        })
    }

    fn key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let m = e.keystroke.modifiers;
        let far = if m.shift { 10 } else { 1 };
        self.hunt
            .update(cx, |h, cx| match e.keystroke.key.as_str() {
                "escape" | "q" => h.stop(cx),
                "enter" | "space" => h.take(m.shift, cx),
                "left" => h.step(-far, 0, cx),
                "right" => h.step(far, 0, cx),
                "up" => h.step(0, -far, cx),
                "down" => h.step(0, far, cx),
                "+" | "=" => h.closer(1, cx),
                "-" => h.closer(-1, cx),
                _ => {}
            })
    }

    fn rolled(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        self.rolled += match e.delta {
            ScrollDelta::Lines(l) => l.y,
            ScrollDelta::Pixels(p) => f32::from(p.y) / 40.,
        };
        let n = self.rolled.trunc();
        if n != 0. {
            self.rolled -= n;
            self.hunt.update(cx, |h, cx| h.closer(n as isize, cx))
        }
    }

    /// the picture in the glass, made again only when something in it changed
    fn lens(
        &mut self,
        spot: Spot,
        dots: usize,
        cell: usize,
        cx: &mut Context<Self>,
    ) -> Arc<RenderImage> {
        if let Some((s, d, c, i)) = &self.lens
            && (*s, *d, *c) == (spot, dots, cell)
        {
            return i.clone();
        }
        let i = picture(glass(
            &self.hunt.read(cx).shots[self.screen],
            spot.x,
            spot.y,
            dots,
            cell,
        ));
        if let Some((.., old)) = self.lens.replace((spot, dots, cell, i.clone())) {
            cx.drop_image(old, None)
        }
        i
    }
}

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        motion::begin(cx.entity_id().as_u64(), t.speed);
        let k = self.scale(window, cx);
        let view = window.viewport_size();
        let h = self.hunt.read(cx);
        let (spot, colour, dots, taken) = (
            h.spot.filter(|s| s.screen == self.screen),
            h.colour(),
            GLASS[h.near],
            h.taken,
        );
        let seen = spot.zip(colour).map(|(s, c)| {
            // whole dots of the screen, or the squares were not square
            let cell = ((WIDE * window.scale_factor()) as usize / dots).max(1);
            let wide = (dots * cell) as f32 / window.scale_factor();
            let one_dot = wide / dots as f32;
            let i = self.lens(s, dots, cell, cx);
            let at = point((s.x as f32 + 0.5) / k, (s.y as f32 + 0.5) / k);
            let (w, hi) = (f32::from(view.width), f32::from(view.height));
            let (gap, whole, tall) = (22., wide + 12., wide + 12. + 46.);
            // beside the pointer, and on its other side where there is no room
            let left = if at.x + gap + whole > w {
                at.x - gap - whole
            } else {
                at.x + gap
            };
            let top = if at.y - gap - tall < 0. {
                at.y + gap
            } else {
                at.y - gap - tall
            };
            let (left, top) = (left.clamp(0., (w - whole).max(0.)), top.min(hi - tall));
            let (ink, name) = (paint(c.ink()), c.name());
            let come = motion::glide_from(motion::key("glass"), 0., 1., 220., 1.);
            let glass = div()
                .absolute()
                .left(px(left))
                .top(px(top + (1. - come) * 10.))
                .w(px(whole))
                .opacity(come.clamp(0., 1.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .size(px(whole))
                        .rounded_full()
                        .bg(paint(c))
                        .shadow(t.shadow())
                        .relative()
                        .child(
                            img(i)
                                .absolute()
                                .top(px(6.))
                                .left(px(6.))
                                .size(px(wide))
                                .rounded_full(),
                        )
                        // two rings, so that one of them is seen on any colour
                        .child(
                            div()
                                .absolute()
                                .size_full()
                                .rounded_full()
                                .border_1()
                                .border_color(ink.alpha(0.35)),
                        )
                        .child(
                            div()
                                .absolute()
                                .top(px(5.))
                                .left(px(5.))
                                .size(px(wide + 2.))
                                .rounded_full()
                                .border_1()
                                .border_color(ink.alpha(0.35)),
                        )
                        .child(
                            div()
                                .absolute()
                                .top(px(6. + (wide - one_dot) / 2. - 2.))
                                .left(px(6. + (wide - one_dot) / 2. - 2.))
                                .size(px(one_dot + 4.))
                                .rounded(px(3.))
                                .border_2()
                                .border_color(ink),
                        ),
                )
                .child(
                    plate(&t)
                        .px(px(14.))
                        .gap(px(9.))
                        .child(
                            div()
                                .flex_none()
                                .size(px(14.))
                                .rounded_full()
                                .bg(paint(c))
                                .border_1()
                                .border_color(t.line),
                        )
                        .child(
                            div()
                                .font_family(mono_font())
                                .text_size(px(14.))
                                .font_weight(FontWeight::BOLD)
                                .child(c.hex()),
                        )
                        .child(
                            div()
                                .whitespace_nowrap()
                                .text_size(px(11.5))
                                .text_color(t.muted)
                                .child(name.0),
                        ),
                );
            // the pointer stays behind when keys move the glass
            let mark = s.by_keys.then(|| {
                div()
                    .absolute()
                    .left(px(at.x - 6.))
                    .top(px(at.y - 6.))
                    .size(px(12.))
                    .rounded_full()
                    .border_2()
                    .border_color(ink)
            });
            (glass, mark)
        });
        // out of the way of a pointer that comes near
        let low = spot.is_some_and(|s| s.y as f32 / k > f32::from(view.height) * 0.75);
        let words = seen.is_some().then(|| {
            let hint = |k: &str, w: &str| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(keycap(k, &t))
                    .child(w.to_string())
            };
            div()
                .absolute()
                .map(|d| {
                    if low {
                        d.top(px(28.))
                    } else {
                        d.bottom(px(28.))
                    }
                })
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .child(
                    plate(&t)
                        .px(px(16.))
                        .gap(px(16.))
                        .text_size(px(12.))
                        .text_color(mix(t.muted, t.fg, 0.4))
                        .child(hint("click", "takes it"))
                        .child(hint(
                            "shift",
                            &match taken {
                                0 => "takes more than one".to_string(),
                                n => format!("{n} taken"),
                            },
                        ))
                        .child(hint("wheel", "closer"))
                        .child(hint("esc", "leave")),
                )
        });
        let (glass, mark) = seen.unzip();
        div()
            .id("pane")
            .size_full()
            .relative()
            .overflow_hidden()
            .font_family(ui_font())
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.fg)
            .cursor(CursorStyle::Crosshair)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|s, e, _, cx| s.key(e, cx)))
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, w, cx| s.moved(e.position, w, cx)))
            .on_scroll(cx.listener(|s, e, _, cx| s.rolled(e, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, _, _| s.pressed = true),
            )
            // when the finger goes up: the window below must not get half of a click
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, e: &MouseUpEvent, w, cx| {
                    if std::mem::take(&mut s.pressed) {
                        s.moved(e.position, w, cx);
                        s.hunt.update(cx, |h, cx| h.take(e.modifiers.shift, cx))
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|s, _, _, cx| s.hunt.update(cx, |h, cx| h.stop(cx))),
            )
            .child(img(self.still.clone()).absolute().size_full())
            .children(mark.flatten())
            .children(words)
            .children(glass)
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

/// lays every screen over itself
async fn lay(shots: Vec<Shot>, cx: &mut AsyncApp) -> Result<async_channel::Receiver<Took>, String> {
    let (tx, rx) = async_channel::unbounded();
    let names: Vec<String> = shots.iter().map(|s| s.name.clone()).collect();
    let (hunt, places) = cx.update(|cx| {
        // gpui tells no names, but makes its own from them
        let all: Vec<_> = cx
            .displays()
            .iter()
            .filter_map(|d| Some((d.uuid().ok()?, d.id())))
            .collect();
        let places: Vec<_> = names
            .iter()
            .map(|n| {
                let u = Uuid::new_v5(&Uuid::NAMESPACE_DNS, n.as_bytes());
                all.iter().find(|a| a.0 == u).map(|a| a.1)
            })
            .collect();
        (cx.new(|_| Hunt::new(shots, tx)), places)
    });
    let mut open = 0;
    let mut why = "no screen to lay it on".to_string();
    for (n, place) in places.into_iter().enumerate() {
        let Some(place) = place else { continue };
        let h = hunt.clone();
        let o = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::default())),
            titlebar: None,
            display_id: Some(place),
            app_id: Some(coral::app::id("cuttle.picker")),
            window_background: WindowBackgroundAppearance::Opaque,
            kind: WindowKind::LayerShell(LayerShellOptions {
                namespace: "reef-cuttle".into(),
                layer: Layer::Overlay,
                anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
                // over the bars too
                exclusive_zone: Some(px(-1.)),
                keyboard_interactivity: KeyboardInteractivity::Exclusive,
                ..Default::default()
            }),
            ..Default::default()
        };
        let t = cx.update(|cx| cx.open_window(o, move |w, cx| cx.new(|cx| Pane::new(h, n, w, cx))));
        match t.await {
            Ok(_) => open += 1,
            Err(e) => why = e.to_string(),
        }
    }
    if open == 0 { Err(why) } else { Ok(rx) }
}

/// Lets somebody choose on the screen. `took` is called for every colour; true when there was at least one.
/// Where the screen can't be copied or nothing can be laid over it, the desktop is asked to do it in its own way
pub async fn pick(
    cx: &mut AsyncApp,
    mut took: impl FnMut(Took, &mut AsyncApp),
) -> Result<bool, String> {
    let ours = if portal::wanted() {
        Err("REEF_PICK".into())
    } else {
        match coral::off(shots).await {
            Ok(v) => lay(v, cx).await,
            Err(e) => Err(e),
        }
    };
    match ours {
        Ok(rx) => {
            let mut any = false;
            while let Ok(t) = rx.recv().await {
                any = true;
                took(t, cx);
                if !t.more {
                    break;
                }
            }
            Ok(any)
        }
        Err(why) => match coral::off(portal::pick).await {
            Ok(Some(colour)) => {
                took(
                    Took {
                        colour,
                        more: false,
                    },
                    cx,
                );
                Ok(true)
            }
            Ok(None) => Ok(false),
            Err(e) => Err(format!("{e} ({why})")),
        },
    }
}

#[cfg(test)]
impl Hunt {
    pub fn state(&self) -> (Option<(usize, usize)>, usize, usize, bool) {
        (
            self.spot.map(|s| (s.x, s.y)),
            GLASS[self.near],
            self.taken,
            self.over,
        )
    }
}
