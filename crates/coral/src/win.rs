//! what every small window needs: a head, words that come and go, a question, a menu, keys, and some pieces to draw with
use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::*;

use crate::kit::*;
use crate::menu::{self, Act, Menu, MenuItem, Menus};
use crate::motion::{self, glide, glide_from, key, turn};
use crate::theme::{Theme, mix};

struct Toast {
    id: u64,
    text: String,
    icon: &'static str,
    bad: bool,
    gone: bool,
}
struct Ask<V> {
    title: String,
    text: String,
    ok: String,
    danger: bool,
    act: Act<V>,
}

pub struct Core<V> {
    pub focus: FocusHandle,
    pub menu: Option<Menu<V>>,
    toast: Option<Toast>,
    ask: Option<Ask<V>>,
    next: u64,
    _subs: Vec<Subscription>,
}

impl<V: Win> Core<V> {
    pub fn new(window: &mut Window, cx: &mut Context<V>) -> Core<V> {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Core {
            focus,
            menu: None,
            toast: None,
            ask: None,
            next: 0,
            _subs: vec![
                cx.observe_global::<Theme>(|_, cx| cx.notify()),
                crate::theme::follow(window, cx),
            ],
        }
    }
    pub fn asks(&self) -> bool {
        self.ask.is_some()
    }
}

pub trait Win: Render + Sized + 'static {
    const TITLE: &'static str;
    const ICON: &'static str;
    fn core(&mut self) -> &mut Core<Self>;
    /// true when the key was for it; `typing`: a field has the keys
    fn key(
        &mut self,
        _k: &str,
        _m: Modifiers,
        _typing: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> bool {
        false
    }
    /// false: not now
    fn may_close(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> bool {
        true
    }

    fn say(&mut self, text: impl Into<String>, icon: &'static str, cx: &mut Context<Self>) {
        told(self, text.into(), icon, false, cx)
    }
    fn wrong(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        told(self, text.into(), "alert-triangle", true, cx)
    }
    fn ask(
        &mut self,
        title: &str,
        text: &str,
        ok: &str,
        danger: bool,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let c = self.core();
        c.menu = None;
        c.ask = Some(Ask {
            title: title.into(),
            text: text.into(),
            ok: ok.into(),
            danger,
            act: Rc::new(act),
        });
        cx.notify();
    }
    fn popup(
        &mut self,
        at: Point<Pixels>,
        items: Vec<MenuItem<Self>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let c = self.core();
        c.next += 1;
        c.menu = Some(Menu::new(at, items, c.next));
        let f = c.focus.clone();
        window.focus(&f, cx);
        cx.notify();
    }
    fn shut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_close(window, cx) {
            window.remove_window()
        }
    }
}

impl<V: Win> Menus for V {
    fn menu(&mut self) -> &mut Option<Menu<V>> {
        &mut self.core().menu
    }
}

fn told<V: Win>(s: &mut V, text: String, icon: &'static str, bad: bool, cx: &mut Context<V>) {
    let c = s.core();
    c.next += 1;
    let id = c.next;
    c.toast = Some(Toast {
        id,
        text,
        icon,
        bad,
        gone: false,
    });
    cx.notify();
    cx.spawn(async move |this, cx| {
        cx.background_executor()
            .timer(Duration::from_secs(if bad { 8 } else { 4 }))
            .await;
        this.update(cx, |s, cx| {
            if let Some(t) = s.core().toast.as_mut().filter(|t| t.id == id) {
                t.gone = true;
                cx.notify()
            }
        })
        .ok();
        cx.background_executor()
            .timer(Duration::from_millis(300))
            .await;
        this.update(cx, |s, cx| {
            if s.core().toast.as_ref().is_some_and(|t| t.id == id) {
                s.core().toast = None;
                cx.notify()
            }
        })
        .ok();
    })
    .detach();
}

/// the first thing in every drawing: the colours of now
pub fn begin<V: Win>(s: &mut V, window: &mut Window, cx: &mut Context<V>) -> Theme {
    let t = cx.global::<Theme>().clone();
    motion::begin(cx.entity_id().as_u64(), t.speed);
    if window.focused(cx).is_none() {
        let f = s.core().focus.clone();
        window.focus(&f, cx)
    }
    t
}

/// Keep the tab strip centered on the window, not in the gap between unequal controls.
pub enum Header {
    Plain(Vec<AnyElement>),
    Tabs {
        left: Vec<AnyElement>,
        tabs: Div,
        right: Vec<AnyElement>,
    },
}

impl From<Vec<AnyElement>> for Header {
    fn from(items: Vec<AnyElement>) -> Self {
        Self::Plain(items)
    }
}

/// the window: the head with what the program puts into it, the body, and everything that lies above
pub fn frame<V: Win>(
    s: &mut V,
    title: impl Into<SharedString>,
    head: impl Into<Header>,
    body: impl IntoElement,
    window: &mut Window,
    t: &Theme,
    cx: &mut Context<V>,
) -> AnyElement {
    let title: SharedString = title.into();
    window.set_window_title(&title);
    let bar = div()
        .h(px(52.))
        .flex_none()
        .w_full()
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(5.))
        .on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move());
    let mark = div().ml(px(6.)).child(icon(V::ICON, 18., t.accent));
    let name = one(title)
        .ml(px(6.))
        .mr(px(10.))
        .text_size(px(14.))
        .font_weight(FontWeight::BOLD);
    let close =
        round("close", "x", 34., false, t).on_click(cx.listener(|s, _, w, cx| s.shut(w, cx)));
    let bar = match head.into() {
        Header::Plain(items) => bar.child(mark).child(name).children(items).child(close),
        Header::Tabs { left, tabs, right } => {
            let side = || div().flex_1().flex().gap(px(5.)).items_center();
            bar.child(side().child(mark).child(name).children(left))
                .child(tabs)
                .child(side().justify_end().children(right).child(close))
        }
    };
    let toast = s.core().toast.as_ref().map(|x| {
        let k = glide_from(
            key(("toast", x.id)),
            0.,
            if x.gone { 0. } else { 1. },
            if x.gone { 200. } else { 380. },
            if x.gone { 0. } else { 1.6 },
        );
        div()
            .absolute()
            .bottom(px(20. - (1. - k) * 26.))
            .left_0()
            .w_full()
            .flex()
            .justify_center()
            .opacity(k.clamp(0., 1.))
            .child(
                sheet(t)
                    .rounded(px(17.))
                    .px(px(14.))
                    .min_h(px(40.))
                    .py(px(8.))
                    .max_w(relative(0.92))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(px(13.))
                    .child(icon(x.icon, 16., if x.bad { t.danger } else { t.accent }))
                    .child(div().min_w_0().line_clamp(3).child(x.text.clone())),
            )
    });
    let ask = s.core().ask.as_ref().map(|a| {
        let d = sheet(t)
            .w(px(420.))
            .max_w(relative(0.94))
            .p(px(22.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .text_size(px(17.))
                    .font_weight(FontWeight::BOLD)
                    .child(a.title.clone()),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(t.muted)
                    .child(a.text.clone()),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .pt(px(6.))
                    .child(
                        button("ask-no", "cancel", false, false, t).on_click(cx.listener(
                            |s, _, _, cx| {
                                s.core().ask = None;
                                cx.notify()
                            },
                        )),
                    )
                    .child(
                        button("ask-yes", &a.ok, true, a.danger, t)
                            .on_click(cx.listener(|s, _, w, cx| agree(s, w, cx))),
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
                    s.core().ask = None;
                    cx.notify()
                }),
            )
            .child(rise(
                "ask",
                div()
                    .child(d)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
                340,
                t,
            ))
    });
    let focus = s.core().focus.clone();
    let menu = menu::view(s, window, t, cx);
    div()
        .id("window")
        .size_full()
        .relative()
        .flex()
        .flex_col()
        .bg(t.panel)
        .text_color(t.fg)
        .font_family(crate::theme::ui_font())
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(13.))
        .line_height(px(18.))
        .track_focus(&focus)
        .on_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| {
            let (m, k) = (e.keystroke.modifiers, e.keystroke.key.as_str());
            if s.core().menu.is_some() {
                menu::key(s, k, w, cx);
                cx.stop_propagation();
                return;
            }
            if s.core().ask.is_some() {
                match k {
                    "escape" => {
                        s.core().ask = None;
                        cx.notify()
                    }
                    "enter" => agree(s, w, cx),
                    _ => {}
                }
                cx.stop_propagation();
                return;
            }
            let typing = !s.core().focus.is_focused(w);
            if s.key(k, m, typing, w, cx) {
                cx.stop_propagation();
                return;
            }
            // plain letters of a field go on to the text system
            if m.control && matches!(k, "w" | "q") || k == "escape" && !typing {
                cx.stop_propagation();
                s.shut(w, cx)
            } else if k == "escape" {
                let f = s.core().focus.clone();
                w.focus(&f, cx);
                cx.stop_propagation();
                cx.notify()
            }
        }))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .h(px(200.))
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(t.accent.alpha(if t.dark { 0.09 } else { 0.13 }), 0.),
                    linear_color_stop(t.accent.alpha(0.), 1.),
                )),
        )
        .child(bar)
        .child(div().flex_1().min_h_0().w_full().relative().child(body))
        .children(toast)
        .children(ask)
        .children(menu)
        .children(edges(window))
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
        .into_any_element()
}

/// Where the desktop leaves the frame to us (gnome does), the borders of the window have to be pulled by something
pub fn edges(window: &Window) -> Option<AnyElement> {
    let Decorations::Client { tiling } = window.window_decorations() else {
        return None;
    };
    if window.is_fullscreen() || window.is_maximized() {
        return None;
    }
    let edge = |e: ResizeEdge, free: bool, c: CursorStyle| {
        free.then(|| {
            div().absolute().occlude().cursor(c).on_mouse_down(
                MouseButton::Left,
                move |_, w, cx| {
                    cx.stop_propagation();
                    w.start_window_resize(e)
                },
            )
        })
    };
    let (wide, corner) = (px(5.), px(12.));
    let (l, r, u, d) = (!tiling.left, !tiling.right, !tiling.top, !tiling.bottom);
    Some(
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .children(
                edge(ResizeEdge::Top, u, CursorStyle::ResizeUpDown)
                    .map(|x| x.top_0().left_0().w_full().h(wide)),
            )
            .children(
                edge(ResizeEdge::Bottom, d, CursorStyle::ResizeUpDown)
                    .map(|x| x.bottom_0().left_0().w_full().h(wide)),
            )
            .children(
                edge(ResizeEdge::Left, l, CursorStyle::ResizeLeftRight)
                    .map(|x| x.top_0().left_0().h_full().w(wide)),
            )
            .children(
                edge(ResizeEdge::Right, r, CursorStyle::ResizeLeftRight)
                    .map(|x| x.top_0().right_0().h_full().w(wide)),
            )
            .children(
                edge(
                    ResizeEdge::TopLeft,
                    u && l,
                    CursorStyle::ResizeUpLeftDownRight,
                )
                .map(|x| x.top_0().left_0().size(corner)),
            )
            .children(
                edge(
                    ResizeEdge::TopRight,
                    u && r,
                    CursorStyle::ResizeUpRightDownLeft,
                )
                .map(|x| x.top_0().right_0().size(corner)),
            )
            .children(
                edge(
                    ResizeEdge::BottomLeft,
                    d && l,
                    CursorStyle::ResizeUpRightDownLeft,
                )
                .map(|x| x.bottom_0().left_0().size(corner)),
            )
            .children(
                edge(
                    ResizeEdge::BottomRight,
                    d && r,
                    CursorStyle::ResizeUpLeftDownRight,
                )
                .map(|x| x.bottom_0().right_0().size(corner)),
            )
            .into_any_element(),
    )
}

fn agree<V: Win>(s: &mut V, w: &mut Window, cx: &mut Context<V>) {
    if let Some(a) = s.core().ask.take() {
        (a.act)(s, w, cx)
    }
    cx.notify()
}

pub fn space() -> AnyElement {
    div().flex_1().into_any_element()
}
pub fn card(t: &Theme) -> Div {
    div()
        .rounded(px(18.))
        .bg(t.card)
        .border_1()
        .border_color(t.line)
}
pub fn soft(s: impl Into<SharedString>, t: &Theme) -> Div {
    div().text_size(px(12.)).text_color(t.muted).child(s.into())
}
pub fn bold(s: impl Into<SharedString>, size: f32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(size * 1.3))
        .font_weight(FontWeight::BOLD)
        .child(s.into())
}

/// how much of something, it grows to its place
pub fn meter(k: impl std::hash::Hash, part: f32, c: Hsla, t: &Theme) -> Div {
    let p = glide_from(key(("meter", key(k))), 0., part.clamp(0., 1.), 520., 0.);
    div().w_full().h(px(6.)).rounded_full().bg(t.control).child(
        div()
            .h_full()
            .rounded_full()
            .bg(c)
            .w(relative(p.max(if part > 0. { 0.01 } else { 0. }))),
    )
}

/// one of some: the plate under the chosen one slides
pub fn tabs<V: 'static>(
    id: &'static str,
    names: &[&str],
    at: usize,
    wide: f32,
    t: &Theme,
    cx: &mut Context<V>,
    f: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + 'static,
) -> Div {
    let x = glide(key((id, "tabs")), at as f32, 320., 1.1);
    let f = Rc::new(f);
    div()
        .flex_none()
        .relative()
        .h(px(34.))
        .p(px(3.))
        .rounded_full()
        .bg(t.card)
        .flex()
        .child(
            div()
                .absolute()
                .top(px(3.))
                .left(px(3. + wide * x))
                .w(px(wide))
                .h(px(28.))
                .rounded_full()
                .bg(t.accent),
        )
        .children(names.iter().enumerate().map(|(i, n)| {
            let (id, f) = (ElementId::from((id, i)), f.clone());
            let k = key(&id);
            let name = id.to_string();
            let on = turn(key((k, "on")), i == at, 200., 0.);
            lively(
                div()
                    .id(id)
                    .debug_selector(move || name)
                    .w(px(wide))
                    .h(px(28.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(mix(mix(t.muted, t.fg, motion::warm(k)), t.accent_fg, on)),
                k,
            )
            .child(n.to_string())
            .on_click(cx.listener(move |s, _, w, cx| {
                f(s, i, w, cx);
                cx.notify()
            }))
        }))
}

/// a line in a list at the side
pub fn side_row(
    id: impl Into<ElementId>,
    ico: &str,
    name: impl Into<SharedString>,
    on: bool,
    t: &Theme,
) -> Stateful<Div> {
    let id = id.into();
    let k = key(&id);
    let (lit, w) = (turn(key((k, "on")), on, 240., 0.), motion::warm(k));
    let label = id.to_string();
    warmed(div().id(id).debug_selector(move || label), k)
        .relative()
        .h(px(36.))
        .flex_none()
        .px(px(11.))
        .rounded(px(12.))
        .flex()
        .items_center()
        .gap(px(10.))
        .cursor_pointer()
        .bg(mix(faint(t.control, w), t.accent.alpha(0.2), lit))
        .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
        .child(icon_as(
            ico,
            17.,
            mix(t.muted, t.accent, lit),
            1. + 0.12 * w,
            0.,
        ))
        .child(one(name).flex_1())
}

/// values from the left to the right, 0 to 1
pub fn graph(v: Vec<f32>, c: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, _, w, _| {
            if v.len() < 2 {
                return;
            }
            let step = b.size.width / (v.len() - 1) as f32;
            let at = |i: usize| {
                point(
                    b.origin.x + step * i as f32,
                    b.origin.y + b.size.height * (1. - v[i].clamp(0., 1.) * 0.96 - 0.02),
                )
            };
            let draw = |p: &mut PathBuilder| {
                for i in 1..v.len() {
                    let (a, z) = (at(i - 1), at(i));
                    let m = (a.x + z.x) / 2.;
                    p.cubic_bezier_to(z, point(m, a.y), point(m, z.y))
                }
            };
            let mut p = PathBuilder::fill();
            p.move_to(point(b.origin.x, b.bottom()));
            p.line_to(at(0));
            draw(&mut p);
            p.line_to(point(b.right(), b.bottom()));
            p.close();
            if let Ok(p) = p.build() {
                w.paint_path(
                    p,
                    linear_gradient(
                        180.,
                        linear_color_stop(c.alpha(0.34), 0.),
                        linear_color_stop(c.alpha(0.03), 1.),
                    ),
                )
            }
            let mut p = PathBuilder::stroke(px(2.));
            p.move_to(at(0));
            draw(&mut p);
            if let Ok(p) = p.build() {
                w.paint_path(p, c)
            }
        },
    )
    .size_full()
}

/// slow work, and what is done with it
pub fn later<V: 'static, R: Send + 'static>(
    cx: &mut Context<V>,
    f: impl FnOnce() -> R + Send + 'static,
    done: impl FnOnce(&mut V, R, &mut Context<V>) + 'static,
) {
    cx.spawn(async move |this, cx| {
        let r = crate::off(f).await;
        this.update(cx, |s, cx| {
            done(s, r, cx);
            cx.notify()
        })
        .ok();
    })
    .detach();
}

/// a program of the system: its words, or what it had against it
pub fn told_by(prog: &str, args: &[&str], stdin: &str) -> Result<String, String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut p = Command::new(prog)
        .args(args)
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{prog}: {e}"))?;
    let (mut i, text) = (p.stdin.take().unwrap(), stdin.to_string());
    let w = std::thread::spawn(move || {
        i.write_all(text.as_bytes()).ok();
    });
    let o = p.wait_with_output().map_err(|e| e.to_string())?;
    w.join().ok();
    if o.status.success() {
        return Ok(String::from_utf8_lossy(&o.stdout).into_owned());
    }
    if prog == "pkexec" && matches!(o.status.code(), Some(126 | 127)) {
        return Err("it was not allowed".into());
    }
    Err(String::from_utf8_lossy(&o.stderr)
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("it did not work")
        .to_string())
}

/// started and left alone
pub fn start(prog: &str, args: &[&str]) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let mut c = Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{prog}: {e}"))?;
    std::thread::spawn(move || c.wait());
    Ok(())
}
