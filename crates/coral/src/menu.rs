//! the menu under the pointer, for any window
use std::path::PathBuf;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::*;

use crate::kit::*;
use crate::motion::{glide_from, key as key_of, turn};
use crate::theme::Theme;

pub type Act<V> = Rc<dyn Fn(&mut V, &mut Window, &mut Context<V>)>;

/// a window that can show one
pub trait Menus: Sized + 'static {
    fn menu(&mut self) -> &mut Option<Menu<Self>>;
}

pub enum MenuItem<V> {
    Line,
    Do {
        title: SharedString,
        icon: &'static str,
        img: Option<PathBuf>,
        keys: String,
        danger: bool,
        on: Option<bool>,
        dot: Option<f32>,
        act: Act<V>,
    },
    More {
        title: SharedString,
        icon: &'static str,
        items: Vec<MenuItem<V>>,
    },
}

pub struct Menu<V> {
    pub at: Point<Pixels>,
    pub items: Vec<MenuItem<V>>,
    pub cursor: Option<usize>,
    pub open: Option<usize>,
    pub inner: Option<usize>,
    pub id: u64,
}

// by hand: a derive would want the window itself to be Clone
impl<V> Clone for MenuItem<V> {
    fn clone(&self) -> Self {
        match self {
            Self::Line => Self::Line,
            Self::Do {
                title,
                icon,
                img,
                keys,
                danger,
                on,
                dot,
                act,
            } => Self::Do {
                title: title.clone(),
                icon,
                img: img.clone(),
                keys: keys.clone(),
                danger: *danger,
                on: *on,
                dot: *dot,
                act: act.clone(),
            },
            Self::More { title, icon, items } => Self::More {
                title: title.clone(),
                icon,
                items: items.clone(),
            },
        }
    }
}
impl<V> Clone for Menu<V> {
    fn clone(&self) -> Self {
        Menu {
            at: self.at,
            items: self.items.clone(),
            cursor: self.cursor,
            open: self.open,
            inner: self.inner,
            id: self.id,
        }
    }
}

impl<V> Menu<V> {
    pub fn new(at: Point<Pixels>, items: Vec<MenuItem<V>>, id: u64) -> Self {
        Menu {
            at,
            items,
            cursor: None,
            open: None,
            inner: None,
            id,
        }
    }
}

impl<V: 'static> MenuItem<V> {
    pub fn act(
        title: impl Into<SharedString>,
        icon: &'static str,
        keys: &str,
        f: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        MenuItem::Do {
            title: title.into(),
            icon,
            img: None,
            keys: keys.into(),
            danger: false,
            on: None,
            dot: None,
            act: Rc::new(f),
        }
    }
    pub fn check(
        title: impl Into<SharedString>,
        icon: &'static str,
        on: bool,
        f: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        MenuItem::Do {
            title: title.into(),
            icon,
            img: None,
            keys: String::new(),
            danger: false,
            on: Some(on),
            dot: None,
            act: Rc::new(f),
        }
    }
}

pub fn key<V: Menus>(s: &mut V, k: &str, window: &mut Window, cx: &mut Context<V>) {
    let Some(m) = s.menu() else { return };
    let real = |v: &[MenuItem<V>]| {
        v.iter()
            .enumerate()
            .filter(|(_, i)| !matches!(i, MenuItem::Line))
            .map(|(i, _)| i)
            .collect::<Vec<_>>()
    };
    let next = |v: &[usize], c: Option<usize>, d: isize| {
        let n = v.len() as isize;
        if n == 0 {
            return None;
        }
        let at = c.and_then(|c| v.iter().position(|x| *x == c));
        Some(
            v[(match at {
                None => {
                    if d > 0 {
                        0
                    } else {
                        n - 1
                    }
                }
                Some(a) => (a as isize + d).rem_euclid(n),
            }) as usize],
        )
    };
    let sub = m.open.and_then(|o| {
        if let Some(MenuItem::More { items, .. }) = m.items.get(o) {
            Some(items.clone())
        } else {
            None
        }
    });
    match k {
        "escape" => {
            if m.inner.is_some() {
                m.inner = None;
                m.open = None
            } else {
                *s.menu() = None
            }
        }
        "up" | "down" => {
            let d = if k == "down" { 1 } else { -1 };
            if m.inner.is_some()
                && let Some(s) = &sub
            {
                m.inner = next(&real(s), m.inner, d)
            } else {
                m.cursor = next(&real(&m.items), m.cursor, d);
                m.open = None
            }
        }
        "left" => {
            m.inner = None;
            m.open = None
        }
        "right" | "enter" | "space" => {
            let item = if let (Some(i), Some(s)) = (m.inner, &sub) {
                s.get(i).cloned()
            } else {
                m.cursor.and_then(|c| m.items.get(c).cloned())
            };
            match item {
                Some(MenuItem::More { items, .. }) => {
                    m.open = m.cursor;
                    m.inner = real(&items).first().copied()
                }
                Some(MenuItem::Do { act, .. }) if k != "right" => {
                    *s.menu() = None;
                    act(s, window, cx)
                }
                _ => {}
            }
        }
        _ => {}
    }
    cx.notify();
}

fn list<V: Menus>(
    m: &Menu<V>,
    items: &[MenuItem<V>],
    inner: bool,
    cap: f32,
    t: &Theme,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let cursor = if inner { m.inner } else { m.cursor };
    sheet(t)
        .id(if inner { "menu-in" } else { "menu" })
        .rounded(px(17.))
        .p(px(6.))
        .min_w(px(218.))
        .max_w(px(330.))
        .max_h(px(cap))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .text_size(px(13.))
        .children(items.iter().enumerate().map(|(i, it)| {
            let on = cursor == Some(i) || !inner && m.open == Some(i);
            let row = |id: usize| {
                let k = turn(
                    key_of(("menu-row", m.id, inner, m.open.filter(|_| inner), id)),
                    on,
                    if on { 90. } else { 200. },
                    0.,
                );
                div()
                    .id(("m", id))
                    .flex_none()
                    .h(px(31.))
                    .pl(px(10. + 3. * k))
                    .pr(px(10.))
                    .rounded(px(11.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .cursor_pointer()
                    .bg(t.accent.alpha(0.2 * k))
            };
            match it {
                MenuItem::Line => div()
                    .flex_none()
                    .h(px(1.))
                    .mx(px(10.))
                    .my(px(5.))
                    .bg(t.line)
                    .into_any_element(),
                MenuItem::Do {
                    title,
                    icon: ic,
                    img: pic,
                    keys,
                    danger,
                    on: check,
                    dot,
                    act,
                } => {
                    let act = act.clone();
                    let c = if *danger { t.danger } else { t.muted };
                    row(i)
                        .when(*danger, |d| d.text_color(t.danger))
                        .child(match (pic, dot) {
                            (Some(p), _) => {
                                img(p.clone()).size(px(18.)).flex_none().into_any_element()
                            }
                            (_, Some(h)) => div()
                                .size(px(17.))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(div().size(px(10.)).rounded_full().bg(t.hue(*h)))
                                .into_any_element(),
                            _ => icon(ic, 17., c).into_any_element(),
                        })
                        .child(one(title.clone()).flex_1())
                        .when(*check == Some(true), |d| {
                            d.child(icon("check", 15., t.accent))
                        })
                        .when(!keys.is_empty(), |d| {
                            d.child(
                                div()
                                    .flex_none()
                                    .text_size(px(11.))
                                    .text_color(t.muted.alpha(0.7))
                                    .child(keys.clone()),
                            )
                        })
                        .on_hover(cx.listener(move |s, h: &bool, _, cx| {
                            if *h && let Some(m) = s.menu() {
                                if inner {
                                    m.inner = Some(i)
                                } else {
                                    m.cursor = Some(i);
                                    m.open = None;
                                    m.inner = None
                                }
                                cx.notify()
                            }
                        }))
                        .on_click(cx.listener(move |s, _, w, cx| {
                            *s.menu() = None;
                            act(s, w, cx);
                            cx.notify()
                        }))
                        .into_any_element()
                }
                MenuItem::More {
                    title, icon: ic, ..
                } => row(i)
                    .child(icon(ic, 17., t.muted))
                    .child(one(title.clone()).flex_1())
                    .child(icon("chevron-right", 13., t.muted))
                    .on_hover(cx.listener(move |s, h: &bool, _, cx| {
                        if *h && let Some(m) = s.menu() {
                            m.cursor = Some(i);
                            m.open = Some(i);
                            m.inner = None;
                            cx.notify()
                        }
                    }))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(m) = s.menu() {
                            m.open = Some(i);
                            cx.notify()
                        }
                    }))
                    .into_any_element(),
            }
        }))
}

pub fn view<V: Menus>(
    s: &mut V,
    window: &Window,
    t: &Theme,
    cx: &mut Context<V>,
) -> Option<AnyElement> {
    let m = s.menu().clone()?;
    let cap = (f32::from(window.viewport_size().height) - 16.).clamp(120., 640.);
    let main = list(&m, &m.items, false, cap, t, cx);
    let high = |v: &[MenuItem<V>]| {
        v.iter()
            .map(|i| {
                if matches!(i, MenuItem::Line) {
                    11.
                } else {
                    31.
                }
            })
            .sum::<f32>()
            + 14.
    };
    let (vw, vh) = (
        f32::from(window.viewport_size().width),
        f32::from(window.viewport_size().height),
    );
    let sub = m
        .open
        .and_then(|o| {
            if let Some(MenuItem::More { items, .. }) = m.items.get(o) {
                Some((o, items.clone()))
            } else {
                None
            }
        })
        .map(|(o, items)| {
            let h = high(&m.items).min(cap);
            let top = f32::from(m.at.y).min(vh - h - 8.).max(8.) + high(&m.items[..o]) - 14.;
            let left = f32::from(m.at.x).min(vw - 260.);
            // no room on the right: it opens to the left
            let x = if left + 262. + 240. > vw {
                (left - 226.).max(8.)
            } else {
                left + 252.
            };
            let y = top.min(vh - high(&items).min(cap) - 8.).max(8.);
            let l = list(&m, &items, true, cap, t, cx);
            let k = glide_from(key_of(("sub", m.id, o)), 0., 1., 220., 1.3);
            div()
                .absolute()
                .left(px(x - (1. - k) * 14.))
                .top(px(y))
                .opacity(k.clamp(0., 1.))
                .child(l)
        });
    let h = high(&m.items).min(cap);
    let (x, y) = (
        f32::from(m.at.x).min(vw - 260.).max(8.),
        f32::from(m.at.y).min(vh - h - 8.).max(8.),
    );
    Some(
        div()
            .id("menu-back")
            .absolute()
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    *s.menu() = None;
                    cx.notify()
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|s, _, _, cx| {
                    *s.menu() = None;
                    cx.notify()
                }),
            )
            .child(
                div().absolute().left(px(x)).top(px(y)).child(rise(
                    ("menu", m.id as usize),
                    div()
                        .child(main.w(px(246.)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
                    220,
                    t,
                )),
            )
            .children(
                sub.map(|s| s.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())),
            )
            .into_any_element(),
    )
}
