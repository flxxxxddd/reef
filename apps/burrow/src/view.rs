//! how the window is drawn
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::*;

use crate::cmd::{self, Cmd};
use crate::files::{Drag, Files, MenuItem, Pane, Place, Rubber, conf, set_conf};
use crate::input::Input;
use crate::kit::*;
use crate::model::{Item, View, date_text, home, plural, size_text, tilde};
use crate::motion::{self, glide, glide_from, key, landing, turn, warm};
use crate::ops::engine;
use crate::preview::Preview;
use crate::theme::{Theme, mix};
use crate::thumbs::Thumbs;

const HEAD: f32 = 52.;

pub fn small(p: &Pane) -> f32 {
    (p.look.zoom * 0.3).clamp(18., 72.).round()
}

/// a name in two lines at the most, broken between words; the end of the second one stays in sight
fn two_lines(s: &str, n: usize) -> (String, Option<String>) {
    let c: Vec<char> = s.chars().collect();
    if c.len() <= n {
        return (s.into(), None);
    }
    let cut = (n / 2..=n)
        .rev()
        .find(|&i| c.get(i) == Some(&' ') || matches!(c.get(i - 1), Some('-' | '_' | '.' | ' ')))
        .unwrap_or(n);
    (
        c[..cut].iter().collect::<String>().trim().into(),
        Some(c[cut..].iter().collect::<String>().trim().into()),
    )
}

fn noted(p: &Pane) -> bool {
    matches!(
        p.at,
        Place::Search { .. } | Place::Recent | Place::Trash | Place::Tag(_)
    )
}

pub fn row_height(p: &Pane) -> f32 {
    if p.grid() {
        p.look.zoom + if noted(p) { 58. } else { 42. } + 16. * motion::density()
    } else {
        (small(p) + 12. * motion::density()).max(if noted(p) { 44. } else { 30. })
    }
}

/// what is under the pointer while something is dragged
struct Ghost {
    drag: Drag,
}
impl Render for Ghost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        let thumb = Thumbs::get(&self.drag.first, false, cx);
        let n = self.drag.paths.len();
        div()
            .p(px(8.))
            .pr(px(12.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(14.))
            .bg(t.float)
            .border_1()
            .border_color(t.border)
            .shadow(t.shadow())
            .text_color(t.fg)
            .font_family(coral::theme::ui_font())
            .text_size(px(12.5))
            .opacity(0.94)
            .child(picture(&self.drag.first, 30., thumb, &t))
            .child(one(self.drag.first.name.clone()).max_w(px(180.)))
            .when(n > 1, |d| {
                d.child(
                    div()
                        .px(px(7.))
                        .rounded_full()
                        .bg(t.accent)
                        .text_color(t.accent_fg)
                        .font_weight(FontWeight::BOLD)
                        .child(n.to_string()),
                )
            })
    }
}

struct Tip(SharedString, String);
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
            .flex()
            .gap(px(8.))
            .items_center()
            .shadow(t.shadow())
            .child(self.0.clone())
            .when(!self.1.is_empty(), |d| d.child(keycap(&self.1, &t)))
    }
}

pub fn tip(c: Cmd) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |_, cx| {
        let d = cmd::def(c);
        cx.new(|_| {
            Tip(
                d.title.into(),
                d.keys.first().map(|k| cmd::nice(k)).unwrap_or_default(),
            )
        })
        .into()
    }
}
pub fn tip_text(s: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let s = s.into();
    move |_, cx| cx.new(|_| Tip(s.clone(), String::new())).into()
}

impl Files {
    fn tool(&self, c: Cmd, on: bool, t: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        round(
            SharedString::from(format!("tool-{c:?}")),
            cmd::def(c).icon,
            34.,
            on,
            t,
        )
        .tooltip(tip(c))
        .on_click(cx.listener(move |s, _, w, cx| s.run(c, w, cx)))
    }

    /// a place that takes files: lights up under them, opens when they stay
    fn takes(
        &self,
        d: Stateful<Div>,
        to: PathBuf,
        open: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let glow = t.accent.alpha(0.3);
        let (a, b, c) = (to.clone(), to.clone(), to.clone());
        let d = d
            .drag_over::<Drag>(move |s, _, _, _| s.bg(glow))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(glow))
            .on_drop(cx.listener(move |s, d: &Drag, w, cx| {
                cx.stop_propagation();
                s.hover = None;
                s.dropped(d.paths.clone(), a.clone(), w.modifiers(), true, cx)
            }))
            .on_drop(cx.listener(move |s, d: &ExternalPaths, w, cx| {
                cx.stop_propagation();
                s.hover = None;
                s.dropped(d.paths().to_vec(), b.clone(), w.modifiers(), false, cx)
            }));
        if !open {
            return d;
        }
        d.on_drag_move(cx.listener(move |s, e: &DragMoveEvent<Drag>, _, cx| {
            let over = e.bounds.contains(&e.event.position);
            let mine = s.hover.as_ref().is_some_and(|h| h.0 == c);
            if !over {
                if mine {
                    s.hover = None
                }
                return;
            }
            if mine || e.drag(cx).paths.contains(&c) {
                return;
            }
            let at = Instant::now();
            s.hover = Some((c.clone(), at));
            let c = c.clone();
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(850))
                    .await;
                this.update(cx, |s, cx| {
                    if s.hover == Some((c.clone(), at)) {
                        s.hover = None;
                        s.go(Place::Dir(c), cx)
                    }
                })
                .ok();
            })
            .detach();
        }))
    }

    // ─── the places ───

    fn place(
        &self,
        id: String,
        ico: &str,
        name: String,
        to: Place,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let on = self.pane().at == to;
        let k = key(&id);
        let (lit, w) = (turn(key((k, "on")), on, 260., 0.), warm(k));
        let ink = to
            .dir()
            .and_then(motion::tint)
            .map(|h| t.hue(h))
            .unwrap_or(t.muted);
        let (go, tab) = (to.clone(), to.clone());
        let d = warmed(div().id(SharedString::from(id)), k)
            .relative()
            .h(px(32.))
            .flex_none()
            .px(px(10.))
            .rounded(px(11.))
            .flex()
            .items_center()
            .gap(px(10.))
            .text_size(px(13.))
            .cursor_pointer()
            .bg(mix(faint(t.control, w), t.accent.alpha(0.2), lit))
            .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
            .child(
                div()
                    .absolute()
                    .left(px(0.))
                    .top(px(16. - 8. * lit))
                    .w(px(3.))
                    .h(px(16. * lit))
                    .rounded_full()
                    .bg(t.accent),
            )
            .child(icon_as(
                ico,
                17.,
                mix(ink, t.accent, lit),
                1. + 0.12 * w,
                0.,
            ))
            .child(one(name).flex_1().relative().left(px(2. * w)))
            .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                w.focus(&s.focus, cx);
                if e.modifiers().control {
                    s.add_tab(go.clone(), cx)
                } else {
                    s.go(go.clone(), cx)
                }
            }))
            .on_aux_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                if e.is_middle_click() {
                    s.add_tab(tab.clone(), cx)
                }
            }));
        match &to {
            Place::Dir(p) => self.takes(d, p.clone(), true, t, cx),
            Place::Trash => self.takes(d, crate::ops::home_trash(), false, t, cx),
            _ => d,
        }
    }

    fn group(
        &self,
        name: &'static str,
        t: &Theme,
        cx: &mut Context<Self>,
        body: Vec<AnyElement>,
    ) -> Option<Div> {
        if body.is_empty() || conf(cx).hidden_groups.contains(name) {
            return None;
        }
        let shut = conf(cx).closed_groups.contains(name);
        let k = turn(key(("group", name)), !shut, 260., 0.);
        let tall = body.len() as f32 * if name == "disks" { 60. } else { 34. };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(
                    div()
                        .id(name)
                        .h(px(28.))
                        .pl(px(10.))
                        .pr(px(6.))
                        .mt(px(8.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .child(label(name, t))
                        .child(icon_as(
                            "chevron-down",
                            12.,
                            t.muted.alpha(0.5),
                            1.,
                            (k - 1.) * 90.,
                        ))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            set_conf(cx, |c| {
                                if !c.closed_groups.remove(name) {
                                    c.closed_groups.insert(name.into());
                                }
                            })
                        })),
                )
                .when(k > 0.01, |d| {
                    d.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .when(k < 1., |d| {
                                d.overflow_hidden().max_h(px(tall * k)).opacity(k)
                            })
                            .children(body),
                    )
                }),
        )
    }

    fn sidebar(&mut self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let c = conf(cx).clone();
        let mut top = vec![
            self.place(
                "home".into(),
                "home",
                "home".into(),
                Place::Dir(home()),
                t,
                cx,
            )
            .into_any_element(),
            self.place(
                "recent".into(),
                "history",
                "recent".into(),
                Place::Recent,
                t,
                cx,
            )
            .into_any_element(),
        ];
        if self.picker.is_none() {
            let n = self.side.trash;
            top.push(
                self.place("trash".into(), "trash", "trash".into(), Place::Trash, t, cx)
                    .when(n > 0, |d| {
                        d.child(
                            div()
                                .text_size(px(11.))
                                .text_color(t.muted)
                                .child(n.to_string()),
                        )
                    })
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|s, e: &MouseDownEvent, w, cx| {
                            cx.stop_propagation();
                            s.show_menu(
                                e.position,
                                vec![Files::item(Cmd::Trashcan), Files::item(Cmd::EmptyTrash)],
                                w,
                                cx,
                            )
                        }),
                    )
                    .into_any_element(),
            );
        }
        let places: Vec<AnyElement> = c
            .places
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let e = crate::model::Entry {
                    path: p.clone(),
                    name: Place::Dir(p.clone()).title(),
                    dir: true,
                    link: None,
                    broken: false,
                    hidden: false,
                    size: 0,
                    mtime: 0,
                    btime: 0,
                    mode: 0,
                    uid: 0,
                    gid: 0,
                    kind: crate::model::Kind::Folder,
                    tags: vec![],
                    note: None,
                    origin: None,
                };
                let (q, n) = (p.clone(), c.places.len());
                self.place(
                    format!("place-{i}"),
                    folder_sign(&e).unwrap_or("folder"),
                    e.name.clone(),
                    Place::Dir(p.clone()),
                    t,
                    cx,
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                        cx.stop_propagation();
                        let (a, b, d) = (q.clone(), q.clone(), q.clone());
                        let mut m = vec![
                            Files::act("open in a new tab", "folder-plus", move |s, _, cx| {
                                s.add_tab(Place::Dir(a.clone()), cx)
                            }),
                            Files::act("terminal in it", "terminal-2", move |s, _, cx| {
                                s.terminal(b.clone(), cx)
                            }),
                            MenuItem::Line,
                        ];
                        if i > 0 {
                            m.push(Files::act("higher", "arrow-up", move |_, _, cx| {
                                set_conf(cx, |c| c.places.swap(i, i - 1))
                            }))
                        }
                        if i + 1 < n {
                            m.push(Files::act("lower", "arrow-down", move |_, _, cx| {
                                set_conf(cx, |c| c.places.swap(i, i + 1))
                            }))
                        }
                        m.push(Files::act("take out of here", "star", move |s, _, cx| {
                            s.star(d.clone(), cx)
                        }));
                        m.push(Files::colour_menu(vec![q.clone()], cx));
                        s.show_menu(e.position, m, w, cx)
                    }),
                )
                .into_any_element()
            })
            .collect();
        let disks: Vec<AnyElement> = self
            .side
            .disks
            .clone()
            .into_iter()
            .map(|d| {
                let busy = self.side.busy.contains(&d.dev);
                let ico = if d.locked {
                    "lock"
                } else if d.mount.as_deref() == Some(Path::new("/")) {
                    "device-desktop"
                } else if d.removable {
                    "device-usb"
                } else {
                    "server"
                };
                let used = d.free.map(|f| 1. - f as f32 / d.size.max(1) as f32);
                let (e, k) = (d.clone(), d.clone());
                let row = match &d.mount {
                    Some(m) => self.place(
                        format!("disk-{}", d.dev),
                        ico,
                        d.name.clone(),
                        Place::Dir(m.clone()),
                        t,
                        cx,
                    ),
                    None => {
                        let hover = t.control;
                        div()
                            .id(SharedString::from(format!("disk-{}", d.dev)))
                            .h(px(32.))
                            .flex_none()
                            .px(px(10.))
                            .rounded(px(11.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .text_size(px(13.))
                            .cursor_pointer()
                            .text_color(t.muted)
                            .hover(move |s| s.bg(hover))
                            .child(icon(ico, 17., t.muted.alpha(0.6)))
                            .child(one(d.name.clone()).flex_1())
                            .on_click(cx.listener(move |s, _, w, cx| s.mount(k.clone(), w, cx)))
                    }
                };
                div()
                    .child(row.when(busy, |r| r.opacity(0.5)).when(
                        d.mount.is_some() && d.mount.as_deref() != Some(Path::new("/")),
                        |r| {
                            r.child(
                                round(
                                    SharedString::from(format!("eject-{}", d.dev)),
                                    if d.removable { "plug-connected-x" } else { "x" },
                                    22.,
                                    false,
                                    t,
                                )
                                .tooltip(tip_text(if d.removable {
                                    "take it out safely"
                                } else {
                                    "unmount"
                                }))
                                .on_click(cx.listener(
                                    move |s, _, _, cx| {
                                        cx.stop_propagation();
                                        s.eject(e.clone(), cx)
                                    },
                                )),
                            )
                        },
                    ))
                    .when_some(used, |x, u| {
                        x.child(
                            div()
                                .mx(px(37.))
                                .mr(px(12.))
                                .mb(px(5.))
                                .child(
                                    div().h(px(3.)).rounded_full().bg(t.control).child(
                                        div()
                                            .h_full()
                                            .rounded_full()
                                            .w(relative(u.clamp(0.01, 1.)))
                                            .bg(if u > 0.93 {
                                                t.danger
                                            } else {
                                                t.accent.alpha(0.75)
                                            }),
                                    ),
                                )
                                .child(
                                    div()
                                        .mt(px(3.))
                                        .text_size(px(10.5))
                                        .text_color(t.muted.alpha(0.8))
                                        .child(format!(
                                            "{} free of {}",
                                            size_text(d.free.unwrap_or(0)),
                                            size_text(d.size)
                                        )),
                                ),
                        )
                    })
                    .into_any_element()
            })
            .collect();
        // one line for a computer, though it may be open in two ways, saved, and seen by tailscale
        use crate::places::Far;
        let here = self.pane().here();
        let mut open: Vec<(crate::places::Mounted, Option<Far>)> = vec![];
        for m in self.side.mounted.clone() {
            let far = Far::of_mount(&m.path);
            match open
                .iter_mut()
                .find(|o| matches!((&o.1, &far), (Some(a), Some(b)) if a.same(b)))
            {
                Some(o) => {
                    if here.as_ref().is_some_and(|h| h.starts_with(&m.path)) {
                        *o = (m, far)
                    }
                }
                None => open.push((m, far)),
            }
        }
        let known = |a: &str| {
            Far::of(a).is_some_and(|f| {
                open.iter()
                    .any(|o| o.1.as_ref().is_some_and(|x| x.same(&f)))
            })
        };
        let peers = self.side.peers.clone();
        let called = |f: Option<&Far>, or: &str| {
            f.and_then(|f| peers.iter().find(|p| p.ip == f.host))
                .map(|p| p.name.clone())
                .filter(|_| f.is_some_and(|f| or.ends_with(&f.host)))
                .unwrap_or_else(|| or.to_string())
        };
        let mut net: Vec<AnyElement> = open
            .iter()
            .cloned()
            .map(|(mut m, far)| {
                m.name = called(far.as_ref(), &m.name);
                let p = m.path.clone();
                self.place(
                    format!("net-{}", m.name),
                    "server",
                    m.name.clone(),
                    Place::Dir(m.path.clone()),
                    t,
                    cx,
                )
                .child(
                    round(
                        SharedString::from(format!("off-{}", m.name)),
                        "x",
                        22.,
                        false,
                        t,
                    )
                    .tooltip(tip_text("disconnect"))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        cx.stop_propagation();
                        s.disconnect(p.clone(), cx)
                    })),
                )
                .into_any_element()
            })
            .collect();
        let line = |id: String, ico: &str, name: String, dim: bool, busy: bool| {
            let k = key(&id);
            let w = warm(k);
            warmed(div().id(SharedString::from(id)), k)
                .h(px(32.))
                .flex_none()
                .px(px(10.))
                .rounded(px(11.))
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(px(13.))
                .cursor_pointer()
                .bg(faint(t.control, w))
                .when(dim || busy, |d| d.opacity(0.55))
                .child(icon_as(ico, 17., t.muted, 1. + 0.12 * w, 0.))
                .child(one(name).flex_1().relative().left(px(2. * w)))
        };
        for (i, v) in c
            .servers
            .iter()
            .enumerate()
            .filter(|(_, v)| !known(&v.address))
        {
            let (a, b) = (v.address.clone(), v.address.clone());
            net.push(
                line(
                    format!("server-{i}"),
                    "server-2",
                    called(Far::of(&v.address).as_ref(), &v.name),
                    false,
                    self.side.busy.contains(&v.address),
                )
                .tooltip(tip_text(v.address.clone()))
                .on_click(cx.listener(move |s, _, w, cx| {
                    s.connect(a.clone(), String::new(), String::new(), false, w, cx)
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                        cx.stop_propagation();
                        let b = b.clone();
                        s.show_menu(
                            e.position,
                            vec![Files::act("forget it", "x", move |_, _, cx| {
                                set_conf(cx, |c| c.servers.retain(|x| x.address != b))
                            })],
                            w,
                            cx,
                        )
                    }),
                )
                .into_any_element(),
            );
        }
        for p in self.side.phones.clone() {
            let b = self.side.busy.contains(&p.id);
            net.push(
                line(
                    format!("phone-{}", p.id),
                    "device-mobile",
                    p.name.clone(),
                    false,
                    b,
                )
                .tooltip(tip_text("files of the phone"))
                .on_click(cx.listener(move |s, _, _, cx| s.phone(p.clone(), cx)))
                .into_any_element(),
            )
        }
        for p in self
            .side
            .peers
            .clone()
            .into_iter()
            .filter(|p| p.online && !matches!(p.os.as_str(), "ios" | "android"))
        {
            let a = format!("sftp://{}/", p.ip);
            if known(&a)
                || Far::of(&a).is_some_and(|f| {
                    c.servers
                        .iter()
                        .any(|s| Far::of(&s.address).is_some_and(|x| x.same(&f)))
                })
            {
                continue;
            }
            let b = self.side.busy.contains(&a);
            net.push(
                line(
                    format!("peer-{}", p.name),
                    "device-laptop",
                    p.name.clone(),
                    false,
                    b,
                )
                .tooltip(tip_text(format!("over tailscale, by sftp: {}", p.ip)))
                .on_click(cx.listener(move |s, _, w, cx| {
                    s.connect(a.clone(), String::new(), String::new(), false, w, cx)
                }))
                .into_any_element(),
            )
        }
        net.push(
            line("connect".into(), "plus", "connect…".into(), true, false)
                .on_click(cx.listener(|s, _, w, cx| s.run(Cmd::Connect, w, cx)))
                .into_any_element(),
        );
        let tags: Vec<AnyElement> = c
            .tags
            .iter()
            .map(|(n, h)| {
                let on = self.pane().at == Place::Tag(n.clone());
                let (n1, n2) = (n.clone(), n.clone());
                let glow = t.accent.alpha(0.3);
                line(format!("tag-{n}"), "tag", n.clone(), false, false)
                    .when(on, |d| d.bg(t.accent.alpha(0.2)))
                    .child(div().size(px(9.)).rounded_full().bg(t.hue(*h)))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        w.focus(&s.focus, cx);
                        s.go(Place::Tag(n1.clone()), cx)
                    }))
                    .drag_over::<Drag>(move |s, _, _, _| s.bg(glow))
                    .on_drop(cx.listener(move |s, d: &Drag, _, cx| {
                        let p = s.pane_mut();
                        p.sel = d.paths.iter().cloned().collect();
                        s.tag(&n2.clone(), cx)
                    }))
                    .into_any_element()
            })
            .collect();
        let w = c.sidebar_width;
        div()
            .w(px(w))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .relative()
            .child(
                div()
                    .h(px(HEAD))
                    .flex_none()
                    .flex()
                    .items_center()
                    .px(px(18.))
                    .gap(px(9.))
                    .text_size(px(14.))
                    .font_weight(FontWeight::BOLD)
                    .child(icon("folder", 18., t.accent))
                    .child("burrow")
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move()),
            )
            .child(
                div()
                    .id("side")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(10.))
                    .pb(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .children(top)
                    .children(self.group("places", t, cx, places))
                    .children(self.group("disks", t, cx, disks))
                    .children(self.group("network", t, cx, net))
                    .children(self.group("tags", t, cx, tags)),
            )
            .child(self.edge("side-edge", "sidebar", w, t, cx).right(px(-4.)))
    }

    /// the line between two parts, to pull them apart
    fn edge(
        &self,
        id: &'static str,
        what: &'static str,
        now: f32,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let on = self.resize.is_some_and(|r| r.0 == what);
        let glow = t.accent.alpha(0.5);
        div()
            .id(id)
            .absolute()
            .top_0()
            .h_full()
            .w(px(8.))
            .cursor(CursorStyle::ResizeLeftRight)
            .flex()
            .justify_center()
            .group("edge")
            .child(
                div()
                    .h_full()
                    .w(px(2.))
                    .when(on, |d| d.bg(glow))
                    .group_hover("edge", move |s| s.bg(glow)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    s.resize = Some((what, f32::from(e.position.x), now))
                }),
            )
    }

    // ─── the bar ───

    fn crumbs(&mut self, wide: f32, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        if let Some((i, ..)) = &self.path_edit {
            return field(t)
                .flex_1()
                .border_color(t.accent.alpha(0.6))
                .child(icon("folder", 15., t.muted))
                .child(i.clone())
                .into_any_element();
        }
        let at = self.pane().at.clone();
        let mut v: Vec<(String, &'static str, Place)> = vec![];
        let of = |d: &Path, v: &mut Vec<(String, &'static str, Place)>| {
            let mut up: Vec<PathBuf> = d.ancestors().map(Path::to_path_buf).collect();
            up.reverse();
            if d.starts_with(home()) {
                up.retain(|p| p.starts_with(home()))
            }
            let far = if d.starts_with("/run") {
                crate::places::root_of(d).map(|r| r.0)
            } else {
                None
            };
            if let Some(r) = &far {
                up.retain(|p| p.starts_with(r))
            }
            for p in up {
                let pl = Place::Dir(p.clone());
                let ico = if p == home() || p == Path::new("/") {
                    pl.icon()
                } else if far.as_ref() == Some(&p) {
                    "server"
                } else {
                    ""
                };
                v.push((pl.title(), ico, pl))
            }
        };
        match &at {
            Place::Dir(d) => of(d, &mut v),
            Place::Archive { file, inner } => {
                if let Some(d) = file.parent() {
                    of(d, &mut v)
                }
                v.push((
                    Place::Archive {
                        file: file.clone(),
                        inner: String::new(),
                    }
                    .title(),
                    "archive",
                    Place::Archive {
                        file: file.clone(),
                        inner: String::new(),
                    },
                ));
                let mut s = String::new();
                for p in inner.split('/').filter(|p| !p.is_empty()) {
                    if !s.is_empty() {
                        s.push('/')
                    }
                    s.push_str(p);
                    v.push((
                        p.into(),
                        "",
                        Place::Archive {
                            file: file.clone(),
                            inner: s.clone(),
                        },
                    ))
                }
            }
            Place::Search { root, .. } => {
                of(root, &mut v);
                v.push(("found".into(), "search", at.clone()))
            }
            o => v.push((o.title(), o.icon(), o.clone())),
        }
        // the end of the way matters more than its beginning
        let len = |x: &(String, &str, Place)| {
            (x.0.chars().count() as f32 * 7.6).min(190.)
                + 26.
                + if x.1.is_empty() { 0. } else { 20. }
        };
        let mut used = 0.;
        let mut from = v.len();
        while from > 0 {
            used += len(&v[from - 1]);
            if used > wide - 40. && from < v.len() {
                break;
            }
            from -= 1
        }
        let cut = v[..from].to_vec();
        let n = v.len();
        let hover = t.control;
        let mut row = div()
            .id("crumbs")
            .flex_1()
            .min_w_0()
            .h(px(36.))
            .px(px(6.))
            .rounded(px(13.))
            .bg(t.field)
            .border_1()
            .border_color(t.line)
            .flex()
            .items_center()
            .overflow_hidden()
            .cursor(CursorStyle::IBeam)
            .on_click(cx.listener(|s, _, w, cx| s.run(Cmd::EditPath, w, cx)));
        if !cut.is_empty() {
            row = row
                .child(
                    div()
                        .id("more")
                        .px(px(6.))
                        .h(px(26.))
                        .flex()
                        .items_center()
                        .rounded(px(9.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .child(icon("dots", 15., t.muted))
                        .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                            cx.stop_propagation();
                            let m = cut
                                .iter()
                                .rev()
                                .map(|(n, _, p)| {
                                    let p2 = p.clone();
                                    Files::act(n.clone(), p.icon(), move |s, _, cx| {
                                        s.go(p2.clone(), cx)
                                    })
                                })
                                .collect();
                            s.show_menu(e.position(), m, w, cx)
                        })),
                )
                .child(icon("chevron-right", 12., t.muted.alpha(0.5)));
        }
        for (i, (name, ico, p)) in v.into_iter().enumerate().skip(from) {
            let last = i + 1 == n;
            let (go, tab) = (p.clone(), p.clone());
            let mut d = div()
                .id(("crumb", i))
                .max_w(px(210.))
                .px(px(8.))
                .h(px(26.))
                .rounded(px(9.))
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(13.))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .map(|d| {
                    if last {
                        d.font_weight(FontWeight::SEMIBOLD)
                    } else {
                        d.text_color(t.muted)
                    }
                })
                .when(!ico.is_empty(), |d| {
                    d.child(icon(ico, 15., if last { t.accent } else { t.muted }))
                })
                .child(one(name))
                .on_click(cx.listener(move |s, _, w, cx| {
                    cx.stop_propagation();
                    if last {
                        s.run(Cmd::EditPath, w, cx)
                    } else {
                        s.go(go.clone(), cx)
                    }
                }))
                .on_aux_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                    if e.is_middle_click() {
                        s.add_tab(tab.clone(), cx)
                    }
                }));
            if let Place::Dir(x) = &p {
                d = self.takes(d, x.clone(), !last, t, cx)
            }
            row = if last {
                row.child(d.with_animation(
                    ElementId::Name(format!("way-{p:?}").into()),
                    Animation::new(t.ms(260)),
                    |d, k| {
                        let k = motion::back(k, 0.);
                        d.opacity(k).ml(px((1. - k) * 14.))
                    },
                ))
            } else {
                row.child(d)
            };
            if !last {
                row = row.child(icon("chevron-right", 12., t.muted.alpha(0.5)))
            }
        }
        row.into_any_element()
    }

    fn bar(&mut self, wide: f32, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let c = conf(cx).clone();
        let p = self.pane();
        let up = self.above().is_some();
        let (back, ahead, view, split) = (
            !p.back.is_empty(),
            !p.ahead.is_empty(),
            p.look.view,
            self.tabs[self.tab].panes.len() == 2,
        );
        let dim = |d: Stateful<Div>, on: bool| if on { d } else { d.opacity(0.35) };
        let views = [
            (Cmd::Grid, View::Grid),
            (Cmd::List, View::List),
            (Cmd::Columns, View::Columns),
            (Cmd::Tree, View::Tree),
        ];
        let compact = wide < 760.;
        let tight = wide < 520.;
        let search: AnyElement = match &self.search {
            Some((i, inside, _)) => {
                let (i, inside) = (i.clone(), *inside);
                field(t)
                    .w(px(if compact { 220. } else { 300. }))
                    .pr(px(5.))
                    .border_color(t.accent.alpha(0.6))
                    .child(icon("search", 15., t.accent))
                    .child(i)
                    .child(
                        chip("inside", "inside", inside, t)
                            .h(px(24.))
                            .tooltip(tip_text("look inside of files too"))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                if let Some(x) = &mut s.search {
                                    x.1 = !inside
                                }
                                s.search_now(cx)
                            })),
                    )
                    .child(
                        round("end-search", "x", 24., false, t).on_click(cx.listener(
                            |s, _, w, cx| {
                                s.end_search(cx);
                                w.focus(&s.focus, cx)
                            },
                        )),
                    )
                    .into_any_element()
            }
            None => self.tool(Cmd::Search, false, t, cx).into_any_element(),
        };
        div()
            .h(px(HEAD))
            .flex_none()
            .pl(px(if c.sidebar { 4. } else { 12. }))
            .pr(px(12.))
            .flex()
            .items_center()
            .gap(px(4.))
            .on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move())
            .when(!c.sidebar, |d| {
                d.child(self.tool(Cmd::Sidebar, false, t, cx))
            })
            .child(dim(self.tool(Cmd::Back, false, t, cx), back))
            .when(!tight, |d| {
                d.child(dim(self.tool(Cmd::Forward, false, t, cx), ahead))
            })
            .child(dim(self.tool(Cmd::Up, false, t, cx), up))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(6.))
                    .flex()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(self.crumbs(
                        wide - if tight {
                            250.
                        } else if compact {
                            330.
                        } else {
                            480.
                        } - if self.search.is_some() { 270. } else { 0. },
                        t,
                        cx,
                    )),
            )
            .child(
                div()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(search),
            )
            .map(|d| {
                if compact {
                    d.child(
                        round(
                            "views",
                            cmd::def(views.iter().find(|v| v.1 == view).unwrap().0).icon,
                            34.,
                            false,
                            t,
                        )
                        .on_click(cx.listener(
                            move |s, e: &ClickEvent, w, cx| {
                                let v = s.pane().look.view;
                                let m = views
                                    .iter()
                                    .map(|(c, x)| {
                                        let c = *c;
                                        Files::check(
                                            cmd::def(c).title,
                                            cmd::def(c).icon,
                                            *x == v,
                                            move |s, w, cx| s.run(c, w, cx),
                                        )
                                    })
                                    .collect();
                                s.show_menu(e.position(), m, w, cx)
                            },
                        )),
                    )
                } else {
                    let views: Vec<_> = views
                        .iter()
                        .filter(|v| self.picker.is_none() || v.1 != View::Columns)
                        .collect();
                    let x = glide(
                        key("view-pill"),
                        views.iter().position(|v| v.1 == view).unwrap_or(0) as f32,
                        340.,
                        1.2,
                    );
                    d.child(
                        div()
                            .relative()
                            .flex()
                            .p(px(2.))
                            .gap(px(1.))
                            .rounded_full()
                            .bg(t.card)
                            .child(
                                div()
                                    .absolute()
                                    .top(px(2.))
                                    .left(px(2. + 31. * x))
                                    .size(px(30.))
                                    .rounded_full()
                                    .bg(t.accent.alpha(0.2)),
                            )
                            .children(views.into_iter().map(|(c, v)| {
                                let c = *c;
                                round_in(
                                    SharedString::from(format!("view-{c:?}")),
                                    cmd::def(c).icon,
                                    30.,
                                    view == *v,
                                    false,
                                    t,
                                )
                                .tooltip(tip(c))
                                .on_click(cx.listener(move |s, _, w, cx| s.run(c, w, cx)))
                            })),
                    )
                }
            })
            .when(!tight, |d| {
                d.child(
                    round("order", "sort-ascending", 34., false, t)
                        .tooltip(tip_text("order"))
                        .on_click(cx.listener(|s, e: &ClickEvent, w, cx| {
                            let m = s.sort_items();
                            s.show_menu(e.position(), m, w, cx)
                        })),
                )
            })
            .when(self.picker.is_none(), |d| {
                d.when(!compact, |d| {
                    d.child(self.tool(Cmd::Split, split, t, cx))
                        .child(self.tool(Cmd::Inspector, c.inspector, t, cx))
                })
                .child(
                    round("all", "dots", 34., false, t)
                        .tooltip(tip_text("more"))
                        .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                            let h = conf(cx).hidden;
                            let mut m = vec![
                                Files::item(Cmd::NewWindow),
                                Files::item(Cmd::NewTab),
                                MenuItem::Line,
                                Files::item(Cmd::NewFolder),
                                Files::item(Cmd::NewFile),
                                MenuItem::Line,
                                Files::item(Cmd::Undo),
                                Files::item(Cmd::Redo),
                                MenuItem::Line,
                                Files::item(Cmd::Split),
                                Files::item(Cmd::Inspector),
                                Files::item(Cmd::Sidebar),
                                Files::check("hidden files", "eye-off", h, |s, w, cx| {
                                    s.run(Cmd::Hidden, w, cx)
                                }),
                                MenuItem::Line,
                                Files::item(Cmd::Palette),
                                Files::item(Cmd::Keys),
                                Files::item(Cmd::Settings),
                            ];
                            if tight {
                                m.insert(0, s.sort_menu());
                                m.insert(1, MenuItem::Line)
                            }
                            m.extend([
                                MenuItem::Line,
                                Files::act("close the window", "x", |s, w, cx| s.close(w, cx)),
                            ]);
                            s.show_menu(e.position(), m, w, cx)
                        })),
                )
            })
            .child(
                round("close", "x", 34., false, t)
                    .on_click(cx.listener(|s, _, w, cx| s.close(w, cx))),
            )
    }

    fn strip(&mut self, t: &Theme, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.tabs.len() < 2 {
            return None;
        }
        let tabs: Vec<AnyElement> = (0..self.tabs.len())
            .map(|i| {
                let (at, id) = {
                    let x = &self.tabs[i];
                    (x.panes[x.on].at.clone(), x.id)
                };
                let on = i == self.tab;
                let k = key(("tab", id));
                let lit = turn(key((k, "on")), on, 220., 0.);
                let come = glide_from(key((k, "come")), 0., 1., 280., 1.1);
                let d = warmed(div().id(("tab", id as usize)), k)
                    .relative()
                    .top(px((1. - come) * 14.))
                    .opacity(come.clamp(0., 1.))
                    .h(px(32.))
                    .min_w(px(90.))
                    .max_w(px(220.))
                    .flex_1()
                    .pl(px(12.))
                    .pr(px(4.))
                    .rounded(px(11.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.5))
                    .cursor_pointer()
                    .group("tab")
                    .bg(mix(
                        mix(t.card, t.control, warm(k)),
                        t.accent.alpha(0.18),
                        lit,
                    ))
                    .text_color(mix(t.muted, t.fg, lit))
                    .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child(icon(at.icon(), 14., if on { t.accent } else { t.muted }))
                    .child(one(at.title()).flex_1())
                    .child(
                        round(("shut", id as usize), "x", 22., false, t)
                            .when(!on, |d| d.opacity(0.))
                            .group_hover("tab", |s| s.opacity(1.))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                cx.stop_propagation();
                                s.close_tab(i, w, cx)
                            })),
                    )
                    .on_click(cx.listener(move |s, _, w, cx| {
                        w.focus(&s.focus, cx);
                        s.to_tab(i, cx)
                    }))
                    .on_aux_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                        if e.is_middle_click() {
                            s.close_tab(i, w, cx)
                        }
                    }))
                    .on_drag_move(cx.listener(move |s, e: &DragMoveEvent<Drag>, _, cx| {
                        if e.bounds.contains(&e.event.position) && s.tab != i {
                            let at = Instant::now();
                            if s.hover
                                .as_ref()
                                .is_some_and(|h| h.0 == Path::new(&format!("tab{i}")))
                            {
                                return;
                            }
                            let k = PathBuf::from(format!("tab{i}"));
                            s.hover = Some((k.clone(), at));
                            cx.spawn(async move |this, cx| {
                                cx.background_executor()
                                    .timer(Duration::from_millis(500))
                                    .await;
                                this.update(cx, |s, cx| {
                                    if s.hover == Some((k, at)) {
                                        s.hover = None;
                                        s.to_tab(i, cx);
                                        cx.notify()
                                    }
                                })
                                .ok();
                            })
                            .detach();
                        }
                    }));
                match at.dir() {
                    Some(p) => self.takes(d, p.into(), false, t, cx).into_any_element(),
                    None => d.into_any_element(),
                }
            })
            .collect();
        Some(
            div()
                .flex_none()
                .h(px(38.))
                .pb(px(6.))
                .px(px(12.))
                .flex()
                .items_center()
                .gap(px(6.))
                .children(tabs)
                .child(self.tool(Cmd::NewTab, false, t, cx)),
        )
    }

    // ─── files ───

    fn cell_events(
        &self,
        d: Stateful<Div>,
        pane: u64,
        ix: usize,
        e: &Item,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (one_click, e1, e2, e3, e5) = (
            conf(cx).single_click,
            e.clone(),
            e.clone(),
            e.clone(),
            e.clone(),
        );
        let d = d
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, ev: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    w.focus(&s.focus, cx);
                    s.menu = None;
                    // a click on one of many may be the start of a drag: they stay chosen until it is over
                    let kept = s
                        .find(pane)
                        .is_some_and(|p| p.sel.contains(&e1.path) && p.sel.len() > 1)
                        && !ev.modifiers.shift
                        && !ev.modifiers.control;
                    s.activate(pane, cx);
                    // opened by the press: a hand that shakes a little makes a drag of the second click
                    if ev.click_count > 1
                        && ev.click_count % 2 == 0
                        && !one_click
                        && !ev.modifiers.shift
                        && !ev.modifiers.control
                    {
                        s.click(pane, ix, Modifiers::default(), cx);
                        s.open_item(e2.clone(), w, cx);
                        return;
                    }
                    if !kept {
                        s.click(pane, ix, ev.modifiers, cx)
                    }
                }),
            )
            .on_click(cx.listener(move |s, ev: &ClickEvent, w, cx| {
                let m = ev.modifiers();
                if m.shift || m.control {
                    return;
                }
                if one_click && ev.click_count() == 1 {
                    s.click(pane, ix, Modifiers::default(), cx);
                    s.open_item(e5.clone(), w, cx)
                } else if ev.click_count() == 1 {
                    s.click(pane, ix, Modifiers::default(), cx)
                }
            }))
            .on_aux_click(cx.listener(move |s, ev: &ClickEvent, _, cx| {
                if ev.is_middle_click() && e3.dir {
                    s.add_tab(Place::Dir(e3.path.clone()), cx)
                }
            }));
        let e4 = e.clone();
        let d = d.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |s, ev: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                s.activate(pane, cx);
                if !s.pane().sel.contains(&e4.path) {
                    s.click(pane, ix, Modifiers::default(), cx)
                }
                s.file_menu(ev.position, w, cx)
            }),
        );
        let sel = self.tabs[self.tab].panes.iter().find(|p| p.id == pane);
        let inside = sel.is_some_and(|p| matches!(p.at, Place::Archive { .. }));
        if inside {
            return d;
        }
        let paths = match sel {
            Some(p) if p.sel.contains(&e.path) => p
                .order
                .iter()
                .filter(|x| p.sel.contains(&x.path))
                .map(|x| x.path.clone())
                .collect(),
            _ => vec![e.path.clone()],
        };
        let d = d
            .on_drag(
                Drag {
                    paths,
                    first: e.clone(),
                },
                |d, _, _, cx| {
                    let d = d.clone();
                    cx.new(|_| Ghost { drag: d })
                },
            )
            // over the edge of the window it becomes a drag of the system, any program can take it
            .external_drag_payload(|d: &Drag, _, _| {
                Some(ExternalDragPayload::Files(FileDragPaths::new(
                    d.paths.iter().map(|p| (p.clone(), p.is_dir())),
                )))
            });
        if e.dir {
            self.takes(d, e.path.clone(), true, t, cx)
        } else {
            d
        }
    }

    fn name_or_input(&self, e: &Item, cx: &App) -> Option<Entity<Input>> {
        let _ = cx;
        self.rename
            .as_ref()
            .filter(|r| r.0 == e.path)
            .map(|r| r.1.clone())
    }

    fn shown_name(&self, e: &Item, cx: &App) -> String {
        if conf(cx).extensions || e.dir {
            e.name.clone()
        } else {
            crate::model::split_name(&e.name).0.to_string()
        }
    }

    fn cell(
        &mut self,
        pane: u64,
        ix: usize,
        nth: usize,
        w: f32,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(p) = self.find(pane) else {
            return div().into_any_element();
        };
        let Some(e) = p.order.get(ix).cloned() else {
            return div().w(px(w)).into_any_element();
        };
        let (landed, way, cols) = (p.landed, p.way, p.cols.max(1));
        let (zoom, h, on, cur, note) = (
            p.look.zoom,
            row_height(p),
            p.sel.contains(&e.path),
            p.cursor == Some(ix),
            noted(p),
        );
        let thumb = if conf(cx).previews {
            Thumbs::get(&e, zoom > 150., cx)
        } else {
            None
        };
        let pale = self.cutting.contains(&e.path) || e.hidden;
        let hover = t.fg.alpha(0.055);
        let all = conf(cx).tags.clone();
        let k = key(("cell", pane, &e.path));
        let (lit, over, come) = (
            turn(key((k, "on")), on, 170., 0.),
            warm(k),
            landing(landed, nth),
        );
        // sorted anew, or more of them in a row: everyone walks to its new place
        let (r, c) = ((ix / cols) as f32, (ix % cols) as f32);
        let dx = ((glide(key((k, "x")), c, 340., 0.) - c) * w).clamp(-w * 3., w * 3.)
            + (1. - come) * 26. * way;
        let dy = ((glide(key((k, "y")), r, 340., 0.) - r) * h).clamp(-h * 2., h * 2.)
            + (1. - come) * if way == 0. { 20. } else { 6. };
        let pop = glide(key((k, "pop")), if on { 1. } else { over }, 300., 2.);
        let d = warmed(
            div().id(ElementId::Name(format!("cell-{}", e.path.display()).into())),
            k,
        )
        .left(px(dx))
        .top(px(dy))
        .when(come < 1., |d| d.opacity(come.clamp(0., 1.)))
        .w(px(w - 8.))
        .h(px(h - 8.))
        .m(px(4.))
        .pt(px(8.))
        .px(px(4.))
        .rounded(px(motion::corners()))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.))
        .border_1()
        .border_color(
            t.accent
                .alpha(0.45 * lit + if cur && !on { 0.25 } else { 0. }),
        )
        .bg(mix(faint(hover, over), t.accent.alpha(0.2), lit))
        .child(
            picture(&e, zoom, thumb, t)
                .top(px(-3. * pop))
                .when(pale, |d| d.opacity(0.5)),
        )
        .child(match self.name_or_input(&e, cx) {
            Some(i) => div()
                .w_full()
                .h(px(26.))
                .px(px(6.))
                .rounded(px(8.))
                .bg(t.float)
                .border_1()
                .border_color(t.accent)
                .flex()
                .items_center()
                .text_size(px(12.5))
                .child(i)
                .into_any_element(),
            None => div()
                .w_full()
                .text_center()
                .text_size(px(12.5))
                .line_height(px(16.))
                .max_h(px(32.))
                .when(on, |d| d.font_weight(FontWeight::MEDIUM))
                .when(pale, |d| d.opacity(0.6))
                .children({
                    let (a, b) = two_lines(&self.shown_name(&e, cx), ((w - 18.) / 7.) as usize);
                    [Some(a), b].into_iter().flatten().map(|s| {
                        div()
                            .w_full()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis_middle()
                            .child(s)
                    })
                })
                .into_any_element(),
        })
        .when(note, |d| {
            d.child(
                one(e.note.clone().unwrap_or_default())
                    .max_w_full()
                    .text_size(px(10.5))
                    .text_color(t.muted.alpha(0.8)),
            )
        })
        .when(!e.tags.is_empty(), |d| {
            d.child(
                div()
                    .absolute()
                    .top(px(8.))
                    .right(px(8.))
                    .child(tag_dots(&e.tags, &all, t)),
            )
        });
        self.cell_events(d.relative(), pane, ix, &e, t, cx)
            .into_any_element()
    }

    fn line(
        &mut self,
        pane: u64,
        row: usize,
        nth: usize,
        wide: f32,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(p) = self.find(pane) else {
            return div().into_any_element();
        };
        let Some(r) = p.rows.get(row).cloned() else {
            return div().into_any_element();
        };
        let h = row_height(p);
        if let Some(g) = r.head {
            return div()
                .h(px(h))
                .px(px(14.))
                .flex()
                .items_end()
                .pb(px(5.))
                .gap(px(8.))
                .child(label(&g, t).text_color(t.accent))
                .child(label(&r.depth.to_string(), t))
                .into_any_element();
        }
        let Some(e) = p.order.get(r.ix).cloned() else {
            return div().into_any_element();
        };
        let (landed, way) = (p.landed, p.way);
        let (size, on, cur, note, tree) = (
            small(p),
            p.sel.contains(&e.path),
            p.cursor == Some(r.ix),
            noted(p),
            p.look.view == View::Tree,
        );
        let open = p.open.contains(&e.path);
        let thumb = if conf(cx).previews {
            Thumbs::get(&e, false, cx)
        } else {
            None
        };
        let pale = self.cutting.contains(&e.path) || e.hidden;
        let hover = t.fg.alpha(0.055);
        let all = conf(cx).tags.clone();
        let count = self.counts.get(&e.path).copied();
        let what = if e.dir {
            count.map(|n| plural(n, "item")).unwrap_or_default()
        } else {
            size_text(e.size)
        };
        let branch = e.path.clone();
        let k = key(("line", pane, &e.path));
        let (lit, over, come) = (
            turn(key((k, "on")), on, 170., 0.),
            warm(k),
            landing(landed, nth),
        );
        let dy = ((glide(key((k, "y")), row as f32, 320., 0.) - row as f32) * h)
            .clamp(-h * 4., h * 4.)
            + (1. - come) * if way == 0. { 14. } else { 0. };
        let d = warmed(
            div().id(ElementId::Name(format!("line-{}", e.path.display()).into())),
            k,
        )
        .relative()
        .left(px((1. - come) * 26. * way))
        .top(px(dy))
        .when(come < 1., |d| d.opacity(come.clamp(0., 1.)))
        .w(px(wide - 12.))
        .h(px(h - 2.))
        .my(px(1.))
        .mx(px(6.))
        .pl(px(8. + r.depth as f32 * 20.))
        .pr(px(12.))
        .rounded(px(motion::corners().min(h / 2.) * 0.75))
        .flex()
        .items_center()
        .gap(px(10.))
        .text_size(px(13.))
        .border_1()
        .border_color(if cur && !on {
            t.accent.alpha(0.25)
        } else {
            transparent_black()
        })
        .bg(mix(faint(hover, over), t.accent.alpha(0.2), lit))
        .when(tree, |d| {
            d.child(if e.dir {
                round(
                    ("branch", row),
                    if open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    20.,
                    false,
                    t,
                )
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |s, _, _, cx| {
                    cx.stop_propagation();
                    s.activate(pane, cx);
                    s.toggle_branch(branch.clone(), cx)
                }))
                .into_any_element()
            } else {
                div().w(px(20.)).flex_none().into_any_element()
            })
        })
        .child(picture(&e, size, thumb, t).when(pale, |d| d.opacity(0.5)))
        .child(match self.name_or_input(&e, cx) {
            Some(i) => div()
                .flex_1()
                .h(px(26.))
                .px(px(8.))
                .rounded(px(8.))
                .bg(t.float)
                .border_1()
                .border_color(t.accent)
                .flex()
                .items_center()
                .child(i)
                .into_any_element(),
            None => div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .when(pale, |d| d.opacity(0.6))
                .child(one(self.shown_name(&e, cx)).when(on, |d| d.font_weight(FontWeight::MEDIUM)))
                .when(note, |d| {
                    d.child(
                        one(e.note.clone().unwrap_or_default())
                            .text_size(px(11.))
                            .text_color(t.muted.alpha(0.85)),
                    )
                })
                .into_any_element(),
        })
        .child(tag_dots(&e.tags, &all, t))
        .when(wide > 420., |d| {
            d.child(
                div()
                    .w(px(84.))
                    .flex_none()
                    .text_right()
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .child(what),
            )
        })
        .when(wide > 560., |d| {
            d.child(
                div()
                    .w(px(142.))
                    .flex_none()
                    .text_right()
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .child(date_text(if note && e.origin.is_some() {
                        e.btime
                    } else {
                        e.mtime
                    })),
            )
        })
        .when(wide > 780., |d| {
            d.child(
                one(e.kind.label())
                    .w(px(110.))
                    .flex_none()
                    .text_right()
                    .text_size(px(12.))
                    .text_color(t.muted.alpha(0.8)),
            )
        });
        self.cell_events(d, pane, r.ix, &e, t, cx)
            .into_any_element()
    }

    fn heads(
        &mut self,
        pane: u64,
        wide: f32,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        use crate::model::SortBy::*;
        let l = self.find(pane).map(|p| p.look.clone()).unwrap_or_default();
        let ico = self.find(pane).map(|p| small(p)).unwrap_or(24.);
        let one = |n: &'static str, b: crate::model::SortBy| {
            let on = l.sort == b;
            let desc = l.desc;
            div()
                .id(n)
                .flex()
                .items_center()
                .gap(px(4.))
                .cursor_pointer()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if on { t.accent } else { t.muted.alpha(0.75) })
                .child(n)
                .when(on, |d| {
                    d.child(icon(
                        if desc { "chevron-down" } else { "chevron-up" },
                        11.,
                        t.accent,
                    ))
                })
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.activate(pane, cx);
                    s.look(
                        |l| {
                            l.desc = if l.sort == b {
                                !l.desc
                            } else {
                                matches!(b, Size | Modified)
                            };
                            l.sort = b
                        },
                        cx,
                    )
                }))
        };
        div()
            .h(px(28.))
            .flex_none()
            .ml(px(6.))
            .pl(px(8. + ico + 10.))
            .pr(px(28.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().flex_1().child(one("name", Name)))
            .when(wide > 420., |d| {
                d.child(
                    div()
                        .w(px(84.))
                        .flex()
                        .justify_end()
                        .child(one("size", Size)),
                )
            })
            .when(wide > 560., |d| {
                d.child(
                    div()
                        .w(px(142.))
                        .flex()
                        .justify_end()
                        .child(one("changed", Modified)),
                )
            })
            .when(wide > 780., |d| {
                d.child(
                    div()
                        .w(px(110.))
                        .flex()
                        .justify_end()
                        .child(one("type", Type)),
                )
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn column(
        &mut self,
        pane: u64,
        k: usize,
        dir: PathBuf,
        items: Vec<Item>,
        scroll: UniformListScrollHandle,
        chosen: Option<PathBuf>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hidden = conf(cx).hidden;
        let mut v: Vec<Item> = items.into_iter().filter(|e| hidden || !e.hidden).collect();
        crate::model::sort(
            &mut v,
            crate::model::SortBy::Name,
            false,
            conf(cx).dirs_first,
        );
        if let Some(i) = chosen
            .as_ref()
            .and_then(|c| v.iter().position(|e| &e.path == c))
            && scroll.0.borrow().base_handle.offset().y == px(0.)
            && i > 12
        {
            scroll.scroll_to_item(i, ScrollStrategy::Center)
        }
        let th = t.clone();
        let n = v.len();
        let d = div()
            .id(("column", k))
            .w(px(216.))
            .flex_none()
            .h_full()
            .border_r_1()
            .border_color(t.line)
            .py(px(4.))
            .child(
                uniform_list(
                    ("col", k),
                    n,
                    cx.processor(move |s, r: std::ops::Range<usize>, _, cx| {
                        r.map(|i| {
                            let e = v[i].clone();
                            let on = chosen.as_ref() == Some(&e.path);
                            let hover = th.fg.alpha(0.055);
                            let thumb = if conf(cx).previews {
                                Thumbs::get(&e, false, cx)
                            } else {
                                None
                            };
                            let to = e.clone();
                            let d = div()
                                .id(("c", i))
                                .w(px(204.))
                                .h(px(30.))
                                .mx(px(5.))
                                .px(px(7.))
                                .rounded(px(9.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_size(px(12.5))
                                .cursor_pointer()
                                .map(|d| {
                                    if on {
                                        d.bg(th.accent.alpha(0.16))
                                    } else {
                                        d.hover(move |s| s.bg(hover))
                                    }
                                })
                                .child(picture(&e, 20., thumb, &th))
                                .child(one(e.name.clone()).flex_1())
                                .when(e.dir, |d| {
                                    d.child(icon("chevron-right", 11., th.muted.alpha(0.6)))
                                })
                                .on_click(cx.listener(move |s, _, w, cx| {
                                    w.focus(&s.focus, cx);
                                    s.activate(pane, cx);
                                    if to.dir {
                                        s.go(Place::Dir(to.path.clone()), cx)
                                    } else {
                                        s.show(vec![to.path.clone()], cx)
                                    }
                                }));
                            if e.dir {
                                s.takes(d, e.path.clone(), true, &th, cx).into_any_element()
                            } else {
                                d.into_any_element()
                            }
                        })
                        .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&scroll)
                .size_full(),
            );
        self.takes(d, dir, false, t, cx).into_any_element()
    }

    fn pane_view(
        &mut self,
        id: u64,
        wide: f32,
        many: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = self.pane().id == id;
        let grid_min = {
            let p = self.find(id).unwrap();
            p.look.zoom + 46. * motion::density()
        };
        let p = self.find(id).unwrap();
        let view = p.look.view;
        let inner = wide - 14.;
        p.cols = if view == View::Grid {
            ((inner - 8.) / grid_min).floor().max(1.) as usize
        } else {
            1
        };
        let (cols, n, rows, scroll, bounds) = (
            p.cols,
            p.order.len(),
            p.rows.len(),
            p.scroll.clone(),
            p.bounds.clone(),
        );
        let (loading, error, at, shown, hidden, filtered) = (
            p.loading,
            p.error.clone(),
            p.at.clone(),
            p.shown_at,
            p.hidden,
            !p.filter.is_empty(),
        );
        let h = row_height(p);
        let cw = (inner - 8.) / cols as f32;
        let above: Vec<_> = if view == View::Columns {
            p.above.clone()
        } else {
            vec![]
        };
        let peek = if view == View::Columns {
            p.peek.clone()
        } else {
            None
        };
        let here = p.here();
        let empty = n == 0 && !(loading && shown.elapsed() < Duration::from_millis(250));
        let th = t.clone();
        let body: AnyElement = if let Some(e) = error {
            self.nothing("lock", &e, "", t)
        } else if empty && loading {
            self.nothing(
                if matches!(at, Place::Search { .. }) {
                    "search"
                } else {
                    "refresh"
                },
                "looking…",
                "",
                t,
            )
        } else if empty {
            let (i, a, b) = match &at {
                _ if filtered => (
                    "filter",
                    "nothing with this name here".to_string(),
                    String::new(),
                ),
                Place::Trash => ("trash", "the trash is empty".into(), String::new()),
                Place::Search { .. } => (
                    "search",
                    "nothing found".into(),
                    "try kind:picture, ext:pdf, size:>10m, date:<7d, or look inside of files"
                        .into(),
                ),
                Place::Tag(_) => (
                    "tag",
                    "no files with this tag".into(),
                    "right click on a file → tags".into(),
                ),
                Place::Recent => ("history", "nothing was opened lately".into(), String::new()),
                _ if matches!(
                    self.picker.as_ref().map(|p| &p.want),
                    Some(crate::picker::Want::Folder { .. } | crate::picker::Want::SaveMany { .. })
                ) =>
                {
                    (
                        "folder-open",
                        "no folders in here".into(),
                        "this one can be chosen".into(),
                    )
                }
                _ if self.picker.as_ref().is_some_and(|p| {
                    p.filters
                        .get(p.filter)
                        .is_some_and(|f| !f.globs.iter().any(|g| g == "*"))
                }) =>
                {
                    (
                        "filter",
                        "no files of this kind here".into(),
                        "the kind is chosen below".into(),
                    )
                }
                _ if hidden > 0 => (
                    "eye-off",
                    format!("only {} here", plural(hidden, "hidden item")),
                    "ctrl h shows them".into(),
                ),
                _ => (
                    "folder-open",
                    "it is empty here".into(),
                    "drop files or press ctrl v".into(),
                ),
            };
            self.nothing(i, &a, &b, t)
        } else if view == View::Grid {
            uniform_list(
                "grid",
                n.div_ceil(cols),
                cx.processor(move |s, r: std::ops::Range<usize>, _, cx| {
                    r.clone()
                        .map(|row| {
                            div()
                                .flex()
                                .h(px(h))
                                .pl(px(4.))
                                .children((0..cols).map(|c| {
                                    let i = row * cols + c;
                                    if i < n {
                                        s.cell(id, i, (row - r.start) * 2 + c, cw, &th, cx)
                                    } else {
                                        div().w(px(cw)).into_any_element()
                                    }
                                }))
                                .into_any_element()
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&scroll)
            .size_full()
            .into_any_element()
        } else {
            let w = if view == View::Columns { 257. } else { inner };
            uniform_list(
                "list",
                rows,
                cx.processor(move |s, r: std::ops::Range<usize>, _, cx| {
                    r.clone()
                        .map(|i| s.line(id, i, i - r.start, w, &th, cx))
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&scroll)
            .size_full()
            .into_any_element()
        };
        let bar = self.scrollbar(
            id,
            if view == View::Grid {
                n.div_ceil(cols)
            } else {
                rows
            },
            h,
            &scroll,
            t,
            cx,
        );
        let rub = self
            .rubber
            .as_ref()
            .filter(|r| r.pane == id && r.moved)
            .map(|r| {
                let o = bounds.get().origin;
                let (a, b) = (r.start - o, r.now - o);
                (
                    a.x.min(b.x),
                    a.y.min(b.y),
                    (a.x - b.x).abs(),
                    (a.y - b.y).abs(),
                )
            });
        let canvas_bounds = bounds.clone();
        let main = div()
            .id(("space", id as usize))
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(
                canvas(move |b, _, _| canvas_bounds.set(b), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .child(body)
            .children(bar)
            .when_some(rub, |d, (x, y, w, h)| {
                d.child(
                    div()
                        .absolute()
                        .left(x)
                        .top(y)
                        .w(w)
                        .h(h)
                        .rounded(px(6.))
                        .bg(t.accent.alpha(0.16))
                        .border_1()
                        .border_color(t.accent.alpha(0.6)),
                )
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                    w.focus(&s.focus, cx);
                    s.menu = None;
                    s.activate(id, cx);
                    let many = s.picker.as_ref().is_none_or(|p| p.many());
                    let p = s.pane_mut();
                    if !e.modifiers.control && !e.modifiers.shift {
                        p.sel.clear()
                    }
                    let base = p.sel.clone();
                    if many {
                        s.rubber = Some(Rubber {
                            pane: id,
                            start: e.position,
                            now: e.position,
                            base,
                            moved: false,
                        })
                    }
                    s.chosen(cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                    s.activate(id, cx);
                    s.pane_mut().sel.clear();
                    s.chosen(cx);
                    s.space_menu(e.position, w, cx)
                }),
            );
        let main = match &here {
            Some(d) => self.takes(main, d.clone(), false, t, cx),
            None => main,
        };
        let animated = div().size_full().flex().child(main);
        let content: AnyElement = if view == View::Columns {
            let mut cs = vec![];
            let room = ((wide - 260. - 250.) / 216.).floor().max(0.) as usize;
            let skip = above.len().saturating_sub(room);
            let way: Vec<PathBuf> = above
                .iter()
                .map(|a| a.0.clone())
                .chain(here.clone())
                .collect();
            for (k, (d, v, s)) in above.into_iter().enumerate().skip(skip) {
                let c = way.get(k + 1).cloned();
                cs.push(self.column(id, k, d, v, s, c, t, cx))
            }
            let last: AnyElement = match peek {
                Some((d, v, s)) => self.column(id, 99, d, v, s, None, t, cx),
                None => div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.details(false, t, cx))
                    .into_any_element(),
            };
            div()
                .size_full()
                .flex()
                .overflow_hidden()
                .children(cs)
                .child(
                    div()
                        .w(px(260.))
                        .flex_none()
                        .h_full()
                        .flex()
                        .border_r_1()
                        .border_color(t.line)
                        .child(animated),
                )
                .child(last)
                .into_any_element()
        } else {
            animated.into_any_element()
        };
        let key = ElementId::Name(format!("arrive-{id}-{:?}", shown).into());
        let filter = self
            .filter
            .as_ref()
            .filter(|f| f.0 == id)
            .map(|f| f.1.clone());
        div()
            .w(px(wide))
            .h_full()
            .flex()
            .flex_col()
            .rounded(px(20.))
            .bg(t.card)
            .border_1()
            .border_color(if many && active {
                t.accent.alpha(0.4)
            } else {
                t.line
            })
            .overflow_hidden()
            .when_some(filter, |d, i| {
                d.child(
                    div().p(px(8.)).pb(px(2.)).child(
                        field(t)
                            .h(px(32.))
                            .border_color(t.accent.alpha(0.5))
                            .child(icon("filter", 14., t.accent))
                            .child(i)
                            .child(label(&n.to_string(), t)),
                    ),
                )
            })
            .when(matches!(view, View::List | View::Tree) && !empty, |d| {
                d.child(self.heads(id, inner, t, cx))
            })
            .child(div().flex_1().min_h_0().p(px(1.)).child(
                if t.speed > 0.01 && (view == View::Columns || empty) {
                    div()
                        .size_full()
                        .child(content)
                        .with_animation(
                            key,
                            Animation::new(t.ms(170)).with_easing(ease_out_quint()),
                            |d, k| d.opacity(0.25 + 0.75 * k),
                        )
                        .into_any_element()
                } else {
                    content
                },
            ))
            .into_any_element()
    }

    pub fn nothing(&self, ico: &str, a: &str, b: &str, t: &Theme) -> AnyElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .child(
                div()
                    .size(px(76.))
                    .rounded_full()
                    .bg(t.accent.alpha(0.1))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon_as(
                        ico,
                        34.,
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
            .when(!b.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(t.muted)
                        .child(b.to_string()),
                )
            })
            .into_any_element()
    }

    fn scrollbar(
        &self,
        id: u64,
        rows: usize,
        h: f32,
        s: &UniformListScrollHandle,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let b = s.0.borrow().base_handle.bounds();
        let (seen, all) = (f32::from(b.size.height), rows as f32 * h);
        if seen <= 1. || all <= seen + 2. {
            return None;
        }
        let len = (seen * seen / all).max(36.);
        let y = -f32::from(s.0.borrow().base_handle.offset().y) / (all - seen) * (seen - len);
        let on = self.thumb_drag.is_some_and(|d| d.0 == id);
        let hot = t.accent.alpha(0.8);
        Some(
            div()
                .id("scrollbar")
                .absolute()
                .right(px(2.))
                .top_0()
                .w(px(10.))
                .h_full()
                .group("sb")
                .child(
                    div()
                        .id("thumb")
                        .absolute()
                        .right(px(1.))
                        .top(px(y.clamp(0., seen - len)))
                        .w(px(5.))
                        .h(px(len))
                        .rounded_full()
                        .bg(if on { hot } else { t.muted.alpha(0.35) })
                        .group_hover("sb", move |s| s.bg(hot).w(px(7.))),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        let top = f32::from(e.position.y - b.origin.y);
                        // on the bar itself it is held where it was taken, beside it jumps there
                        let grip = if top >= y && top <= y + len {
                            top - y
                        } else {
                            len / 2.
                        };
                        s.thumb_drag = Some((id, grip));
                        s.scroll_to(id, f32::from(e.position.y), cx);
                    }),
                ),
        )
    }

    fn scroll_to(&mut self, id: u64, y: f32, cx: &mut Context<Self>) {
        let Some((_, grip)) = self.thumb_drag else {
            return;
        };
        let Some(p) = self.find(id) else { return };
        let rows = if p.grid() {
            p.order.len().div_ceil(p.cols.max(1))
        } else {
            p.rows.len()
        };
        let all = rows as f32 * row_height(p);
        let h = p.scroll.0.borrow().base_handle.clone();
        let (top, seen) = (
            f32::from(h.bounds().origin.y),
            f32::from(h.bounds().size.height),
        );
        let len = (seen * seen / all).max(36.);
        let k = ((y - top - grip) / (seen - len).max(1.)).clamp(0., 1.);
        h.set_offset(point(px(0.), px(-k * (all - seen))));
        cx.notify();
    }

    fn rub(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(r) = &mut self.rubber else { return };
        r.now = e.position;
        if !r.moved && (r.now - r.start).magnitude() < 5. {
            return;
        }
        r.moved = true;
        let (id, a, b, base) = (r.pane, r.start, r.now, r.base.clone());
        let Some(p) = self.find(id) else { return };
        let o = p.bounds.get();
        let y0 = f32::from(p.scroll.0.borrow().base_handle.offset().y);
        let h = row_height(p);
        let (l, t) = (
            f32::from(a.x.min(b.x) - o.origin.x),
            f32::from(a.y.min(b.y) - o.origin.y) - y0,
        );
        let (rt, bt) = (
            f32::from(a.x.max(b.x) - o.origin.x),
            f32::from(a.y.max(b.y) - o.origin.y) - y0,
        );
        let cw = f32::from(o.size.width) / p.cols.max(1) as f32;
        let mut sel = base;
        let from = (t / h).floor().max(0.) as usize;
        let to = (bt / h).floor().max(0.) as usize;
        if p.grid() {
            for row in from..=to {
                for c in 0..p.cols {
                    let x = c as f32 * cw;
                    if x + cw - 14. < l
                        || x + 14. > rt
                        || (row as f32 + 1.) * h - 14. < t
                        || row as f32 * h + 12. > bt
                    {
                        continue;
                    }
                    if let Some(e) = p.order.get(row * p.cols + c) {
                        sel.insert(e.path.clone());
                    }
                }
            }
        } else {
            for r in from..=to {
                if let Some(e) = p.rows.get(r).and_then(|r| p.order.get(r.ix)) {
                    sel.insert(e.path.clone());
                }
            }
        }
        // near the edge the list goes on
        let handle = p.scroll.0.borrow().base_handle.clone();
        let rows = if p.grid() {
            p.order.len().div_ceil(p.cols.max(1))
        } else {
            p.rows.len()
        };
        let most = (rows as f32 * h - f32::from(o.size.height)).max(0.);
        let y = f32::from(b.y - o.origin.y);
        let push = if y < 24. {
            14.
        } else if y > f32::from(o.size.height) - 24. {
            -14.
        } else {
            0.
        };
        if push != 0. {
            let n = (y0 + push).clamp(-most, 0.);
            if let Some(r) = &mut self.rubber {
                r.start.y += px(n - y0)
            }
            handle.set_offset(point(px(0.), px(n)))
        }
        self.find(id).unwrap().sel = sel;
        cx.notify();
    }

    // ─── what is known about the chosen ───

    fn details(&mut self, full: bool, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let v = self.pane().picked();
        let c = conf(cx).clone();
        let line = |a: &str, b: String| {
            div()
                .flex()
                .justify_between()
                .gap(px(12.))
                .text_size(px(12.))
                .child(div().flex_none().text_color(t.muted).child(a.to_string()))
                .child(one(b))
        };
        if v.is_empty() {
            let p = self.pane();
            if !full {
                return self.nothing("photo", "choose a file", "", t);
            }
            let (n, d) = (p.order.len(), p.order.iter().filter(|e| e.dir).count());
            let size: u64 = p.order.iter().map(|e| e.size).sum();
            let e = p.here().and_then(|d| crate::model::Entry::read(&d));
            return div()
                .p(px(16.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.))
                .when_some(e, |x, e| {
                    x.child(picture(&e, 110., None, t)).child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::BOLD)
                            .child(Place::Dir(e.path.clone()).title()),
                    )
                })
                .child(
                    div()
                        .w_full()
                        .mt(px(8.))
                        .flex()
                        .flex_col()
                        .gap(px(7.))
                        .child(line("folders", d.to_string()))
                        .child(line("files", (n - d).to_string()))
                        .child(line("size of files", size_text(size)))
                        .when_some(p.space, |x, s| x.child(line("free here", size_text(s.0)))),
                )
                .into_any_element();
        }
        if v.len() > 1 {
            let size: u64 = v.iter().map(|e| e.size).sum();
            let d = v.iter().filter(|e| e.dir).count();
            let pics: Vec<AnyElement> = v
                .iter()
                .take(3)
                .enumerate()
                .rev()
                .map(|(i, e)| {
                    let th = Thumbs::get(e, false, cx);
                    div()
                        .absolute()
                        .top(px(8. + i as f32 * 14.))
                        .left(px(20. + i as f32 * 26.))
                        .child(picture(e, 92., th, t))
                        .into_any_element()
                })
                .collect();
            return div()
                .p(px(16.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.))
                .child(div().relative().w(px(190.)).h(px(140.)).children(pics))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::BOLD)
                        .child(plural(v.len(), "item")),
                )
                .child(
                    div()
                        .w_full()
                        .mt(px(8.))
                        .flex()
                        .flex_col()
                        .gap(px(7.))
                        .child(line("folders", d.to_string()))
                        .child(line("files", (v.len() - d).to_string()))
                        .child(line("size of files", size_text(size))),
                )
                .into_any_element();
        }
        let e = v[0].clone();
        let known = self
            .inspect
            .as_ref()
            .filter(|i| i.0 == e.path && i.1 == e.mtime)
            .map(|i| i.2.clone());
        let thumb = Thumbs::get(&e, true, cx);
        let wide = if full { c.inspector_width - 34. } else { 230. };
        let mut extra = String::new();
        let pic: AnyElement = match &known {
            Some(Preview::Image { img: i, w, h }) => {
                extra = format!("{w} × {h}");
                let k = (wide / *w as f32).min(240. / *h as f32).min(1.);
                div()
                    .w(px(*w as f32 * k))
                    .h(px(*h as f32 * k))
                    .rounded(px(12.))
                    .overflow_hidden()
                    .child(img(i.clone()).size_full().rounded(px(12.)))
                    .into_any_element()
            }
            Some(Preview::Text { lines, .. }) => div()
                .w_full()
                .h(px(210.))
                .p(px(10.))
                .rounded(px(12.))
                .bg(t.field)
                .overflow_hidden()
                .font_family(coral::theme::mono_font())
                .text_size(px(9.))
                .line_height(px(13.))
                .children(lines.iter().take(16).map(|l| self.code_line(l, t)))
                .into_any_element(),
            Some(Preview::Font { img: i }) => div()
                .w_full()
                .h(px(150.))
                .child(img(i.clone()).size_full().object_fit(ObjectFit::Contain))
                .into_any_element(),
            Some(Preview::Media {
                secs, about, w, h, ..
            }) => {
                extra = [
                    crate::preview::clock(*secs),
                    if *w > 0 {
                        format!("{w} × {h}")
                    } else {
                        about.clone()
                    },
                ]
                .join("  ·  ");
                picture(&e, 170.0f32.min(wide), thumb, t).into_any_element()
            }
            Some(Preview::Inside { count, .. }) => {
                extra = plural(*count, "file") + " inside";
                picture(&e, 120., thumb, t).into_any_element()
            }
            _ => picture(
                &e,
                if thumb.is_some() {
                    190.0f32.min(wide)
                } else {
                    120.
                },
                thumb,
                t,
            )
            .into_any_element(),
        };
        let size = if e.dir {
            self.sizes
                .get(&e.path)
                .map(|s| format!("{}{}", size_text(s.0), if s.3 { "" } else { "…" }))
                .unwrap_or_default()
        } else {
            size_text(e.size)
        };
        let count = self.counts.get(&e.path).copied();
        let weigh = e.path.clone();
        div()
            .id("details")
            .size_full()
            .overflow_y_scroll()
            .p(px(16.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.))
            .child(rise(
                ElementId::Name(format!("pic-{}", e.path.display()).into()),
                div().child(pic),
                280,
                t,
            ))
            .child(
                div()
                    .w_full()
                    .text_center()
                    .text_size(px(14.))
                    .font_weight(FontWeight::BOLD)
                    .line_clamp(3)
                    .child(e.name.clone()),
            )
            .when(!extra.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(t.muted)
                        .text_center()
                        .child(extra),
                )
            })
            .child(
                div()
                    .w_full()
                    .mt(px(6.))
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .child(line("type", e.kind.label().into()))
                    .map(|d| {
                        if e.dir && size.is_empty() {
                            d.child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .text_size(px(12.))
                                    .child(div().text_color(t.muted).child("size"))
                                    .child(
                                        div()
                                            .id("weigh")
                                            .text_color(t.accent)
                                            .cursor_pointer()
                                            .child("count")
                                            .on_click(cx.listener(move |s, _, _, cx| {
                                                s.weigh(weigh.clone(), cx)
                                            })),
                                    ),
                            )
                        } else {
                            d.child(line("size", size))
                        }
                    })
                    .when_some(count, |d, n| d.child(line("inside", plural(n, "item"))))
                    .child(line("changed", date_text(e.mtime)))
                    .child(line("made", date_text(e.btime)))
                    .when_some(e.link.clone(), |d, l| d.child(line("leads to", tilde(&l))))
                    .when_some(
                        e.origin.as_ref().and_then(|o| o.parent()).map(tilde),
                        |d, l| d.child(line("was in", l)),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .mt(px(4.))
                    .flex()
                    .flex_wrap()
                    .gap(px(5.))
                    .children(c.tags.iter().map(|(n, h)| {
                        let on = e.tags.contains(n);
                        let k = n.clone();
                        div()
                            .id(SharedString::from(format!("t-{n}")))
                            .h(px(24.))
                            .px(px(9.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(11.5))
                            .cursor_pointer()
                            .bg(if on {
                                t.hue(*h).alpha(0.28)
                            } else {
                                t.control.alpha(0.05)
                            })
                            .border_1()
                            .border_color(if on { t.hue(*h).alpha(0.6) } else { t.line })
                            .child(div().size(px(7.)).rounded_full().bg(t.hue(*h)))
                            .child(n.clone())
                            .on_click(cx.listener(move |s, _, _, cx| s.tag(&k, cx)))
                    })),
            )
            .into_any_element()
    }

    pub fn weigh(&mut self, d: PathBuf, cx: &mut Context<Self>) {
        let (tx, rx) = async_channel::unbounded();
        let p = d.clone();
        std::thread::spawn(move || {
            let stop = std::sync::atomic::AtomicBool::new(false);
            let r = crate::model::weigh(&p, &stop, &mut |b, f, d| {
                if tx.try_send((b, f, d, false)).is_err() {
                    stop.store(true, Relaxed)
                }
            });
            tx.try_send((r.0, r.1, r.2, true)).ok();
        });
        cx.spawn(async move |this, cx| {
            while let Ok(mut x) = rx.recv().await {
                while let Ok(y) = rx.try_recv() {
                    x = y
                }
                if this
                    .update(cx, |s, cx| {
                        s.sizes.insert(d.clone(), x);
                        cx.notify()
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
            }
        })
        .detach();
    }

    pub fn code_line(&self, l: &crate::preview::Line, t: &Theme) -> Div {
        let color = |c: u8| match c {
            1 => t.muted.alpha(0.6),
            2 => t.hue(140.),
            3 => t.accent,
            4 => t.hue(26.),
            5 => t.hue(214.),
            6 => t.hue(48.),
            7 => t.hue(338.),
            8 => t.accent,
            _ => t.fg,
        };
        let hl: Vec<(std::ops::Range<usize>, HighlightStyle)> =
            l.1.iter()
                .filter(|r| l.0.is_char_boundary(r.0.start) && l.0.is_char_boundary(r.0.end))
                .map(|(r, c)| {
                    (
                        r.clone(),
                        HighlightStyle {
                            color: Some(color(*c)),
                            ..Default::default()
                        },
                    )
                })
                .collect();
        div().whitespace_nowrap().child(
            StyledText::new(if l.0.is_empty() {
                " ".to_string()
            } else {
                l.0.clone()
            })
            .with_highlights(hl),
        )
    }

    // ─── below ───

    fn status(&mut self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = self.pane();
        let v: Vec<&Item> = p.order.iter().filter(|e| p.sel.contains(&e.path)).collect();
        let size: u64 = v.iter().map(|e| e.size).sum();
        let mut a = if v.is_empty() {
            plural(p.order.len(), "item")
        } else {
            format!("{} of {} chosen", v.len(), p.order.len())
        };
        if size > 0 {
            a += &format!("  ·  {}", size_text(size))
        }
        if v.is_empty() && p.hidden > 0 {
            a += &format!("  ·  {} hidden", p.hidden)
        }
        if p.loading {
            a += "  ·  reading…"
        }
        let zoom = p.look.zoom;
        let jobs = engine().jobs.lock().unwrap().clone();
        let free = p.space;
        let typed = self.key_help.clone();
        let (zoom_at, set) = (self.zoom_at.clone(), self.zoom_at.clone());
        div()
            .h(px(38.))
            .flex_none()
            .px(px(18.))
            .flex()
            .items_center()
            .gap(px(14.))
            .text_size(px(12.))
            .text_color(t.muted)
            .child(one(a))
            .when(!typed.is_empty(), |d| {
                d.child(
                    div()
                        .px(px(9.))
                        .py(px(2.))
                        .rounded_full()
                        .bg(t.accent)
                        .text_color(t.accent_fg)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(typed),
                )
            })
            .child(div().flex_1())
            .when(!jobs.is_empty(), |d| {
                let k = jobs.iter().filter_map(|j| j.part()).sum::<f32>() / jobs.len() as f32;
                let hover = t.control;
                d.child(
                    div()
                        .id("jobs")
                        .h(px(27.))
                        .px(px(11.))
                        .rounded_full()
                        .bg(t.card)
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .text_color(t.fg)
                        .child(icon(jobs[0].icon, 14., t.accent))
                        .child(
                            one(if jobs.len() == 1 {
                                jobs[0].title.clone()
                            } else {
                                plural(jobs.len(), "job")
                            })
                            .max_w(px(220.)),
                        )
                        .child(
                            div()
                                .w(px(70.))
                                .h(px(4.))
                                .rounded_full()
                                .bg(t.control)
                                .child(
                                    div().h_full().rounded_full().bg(t.accent).w(relative(glide(
                                        key("jobs-part"),
                                        k.max(0.03),
                                        220.,
                                        0.,
                                    ))),
                                ),
                        )
                        .on_click(cx.listener(|s, _, w, cx| s.run(Cmd::Jobs, w, cx))),
                )
            })
            .when_some(free, |d, s| {
                d.child(div().flex_none().child(format!("{} free", size_text(s.0))))
            })
            .child(
                div()
                    .id("zoom")
                    .w(px(90.))
                    .h(px(20.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .relative()
                    .child(
                        canvas(move |b, _, _| set.set(b), |_, _, _, _| {})
                            .absolute()
                            .size_full(),
                    )
                    .child(
                        div().w_full().h(px(4.)).rounded_full().bg(t.control).child(
                            div()
                                .h_full()
                                .rounded_full()
                                .bg(t.accent.alpha(0.8))
                                .w(relative((zoom - 32.) / 224.)),
                        ),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px((zoom - 32.) / 224. * 78.))
                            .size(px(12.))
                            .rounded_full()
                            .bg(t.accent),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let b = zoom_at.get();
                            let x = (f32::from(e.position.x - b.origin.x)
                                / f32::from(b.size.width).max(1.))
                            .clamp(0., 1.);
                            let z = (x * 224. + 32.).round();
                            s.pane_mut().look.zoom = z;
                            s.resize = Some(("zoom", f32::from(e.position.x), z));
                            cx.notify()
                        }),
                    ),
            )
    }

    fn jobs_sheet(&mut self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.jobs_open {
            return None;
        }
        let jobs = engine().jobs.lock().unwrap().clone();
        let past: Vec<String> = engine()
            .undo
            .lock()
            .unwrap()
            .iter()
            .rev()
            .take(5)
            .map(|p| p.title.clone())
            .collect();
        let d = sheet(t)
            .absolute()
            .right(px(16.))
            .bottom(px(44.))
            .w(px(380.))
            .p(px(14.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::BOLD)
                            .child("what is going on"),
                    )
                    .child(round("jobs-x", "x", 26., false, t).on_click(cx.listener(
                        |s, _, _, cx| {
                            s.jobs_open = false;
                            cx.notify()
                        },
                    ))),
            )
            .when(jobs.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(12.5))
                        .text_color(t.muted)
                        .child("nothing right now"),
                )
            })
            .children(jobs.iter().map(|j| {
                let (paused, part) = (j.paused.load(Relaxed), j.part());
                let (done, total, speed) = (j.done.load(Relaxed), j.total.load(Relaxed), j.speed());
                let bytes = matches!(
                    j.task,
                    crate::ops::Task::Copy { .. } | crate::ops::Task::Move { .. }
                ) && total > j.files.load(Relaxed) + 1;
                let mut a = if j.state() == crate::ops::State::Waiting {
                    "waits for its turn".into()
                } else if paused {
                    "paused".into()
                } else if part.is_none() {
                    "counting…".to_string()
                } else {
                    j.current.lock().unwrap().clone()
                };
                if bytes && part.is_some() && !paused {
                    let left = if speed > 1. {
                        crate::preview::clock(total.saturating_sub(done) as f64 / speed)
                    } else {
                        "…".into()
                    };
                    a = format!(
                        "{} of {}  ·  {}/s  ·  {left} left",
                        size_text(done),
                        size_text(total),
                        size_text(speed as u64)
                    )
                }
                let (j1, j2, id) = (j.clone(), j.clone(), j.id as usize);
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(icon(j.icon, 18., t.accent))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(5.))
                            .child(
                                one(j.title.clone())
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(
                                div().w_full().h(px(5.)).rounded_full().bg(t.control).child(
                                    div()
                                        .h_full()
                                        .rounded_full()
                                        .bg(if paused { t.muted } else { t.accent })
                                        .w(relative(glide(
                                            key(("job", id)),
                                            part.unwrap_or(0.04).max(0.02),
                                            220.,
                                            0.,
                                        ))),
                                ),
                            )
                            .child(one(a).text_size(px(11.)).text_color(t.muted)),
                    )
                    .child(
                        round(
                            ("pause", id),
                            if paused {
                                "player-play"
                            } else {
                                "player-pause"
                            },
                            28.,
                            false,
                            t,
                        )
                        .on_click(cx.listener(move |_, _, _, cx| {
                            j1.paused.store(!paused, Relaxed);
                            cx.notify()
                        })),
                    )
                    .child(
                        round(("stop", id), "x", 28., false, t).on_click(cx.listener(
                            move |_, _, _, cx| {
                                j2.stop();
                                cx.notify()
                            },
                        )),
                    )
            }))
            .when(!past.is_empty(), |d| {
                d.child(div().h(px(1.)).bg(t.line))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(label("done before", t))
                            .child(
                                chip("undo", "undo the last", false, t)
                                    .on_click(cx.listener(|s, _, w, cx| s.run(Cmd::Undo, w, cx))),
                            ),
                    )
                    .children(
                        past.into_iter()
                            .map(|p| one(p).text_size(px(12.)).text_color(t.muted)),
                    )
            });
        Some(rise("jobs-sheet", d, 200, t))
    }

    fn toast_list(&mut self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .absolute()
            .bottom(px(48.))
            .left_0()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .children(self.toasts.clone().into_iter().map(|x| {
                let id = x.id;
                let act = x.act.clone();
                let d = sheet(t)
                    .rounded(px(17.))
                    .pl(px(14.))
                    .pr(px(7.))
                    .h(px(40.))
                    .max_w(px(560.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(px(13.))
                    .child(icon(x.icon, 16., if x.bad { t.danger } else { t.accent }))
                    .child(one(x.text))
                    .when_some(act, |d, (l, f)| {
                        d.child(
                            chip(("act", id as usize), &l, true, t).on_click(cx.listener(
                                move |s, _, w, cx| {
                                    s.hush(id, cx);
                                    f(s, w, cx)
                                },
                            )),
                        )
                    })
                    .child(
                        round(("toast", id as usize), "x", 26., false, t)
                            .on_click(cx.listener(move |s, _, _, cx| s.hush(id, cx))),
                    );
                let k = glide_from(
                    key(("toast", id)),
                    0.,
                    if x.gone { 0. } else { 1. },
                    if x.gone { 200. } else { 380. },
                    if x.gone { 0. } else { 1.6 },
                );
                div()
                    .h(px(40. * k.clamp(0., 1.)))
                    .relative()
                    .top(px((1. - k) * 26.))
                    .opacity(k.clamp(0., 1.))
                    .child(d)
            }))
    }

    // ─── menus ───

    fn path_help(
        &self,
        left: f32,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let (_, v, at, _) = self.path_edit.as_ref()?;
        if v.is_empty() {
            return None;
        }
        let at = *at;
        Some(
            sheet(t)
                .absolute()
                .top(px(HEAD - 2.))
                .left(px(left))
                .w(px(380.))
                .p(px(6.))
                .children(v.iter().enumerate().map(|(i, p)| {
                    let q = p.clone();
                    let hover = t.control;
                    div()
                        .id(("help", i))
                        .h(px(30.))
                        .px(px(10.))
                        .rounded(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .text_size(px(13.))
                        .cursor_pointer()
                        .when(i == at, |d| d.bg(t.accent.alpha(0.2)))
                        .hover(move |s| s.bg(hover))
                        .child(icon("folder", 15., t.accent))
                        .child(one(tilde(p)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |s, _, w, cx| {
                                cx.stop_propagation();
                                s.path_edit = None;
                                w.focus(&s.focus, cx);
                                s.go(Place::Dir(q.clone()), cx)
                            }),
                        )
                })),
        )
    }
}

impl Render for Files {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut t = cx.global::<Theme>().clone();
        let c = conf(cx).clone();
        t.speed *= motion::factor();
        t.calm = c.motion < 2;
        motion::begin(cx.entity_id().as_u64(), t.speed);
        // a field that went away took the keys with it
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx)
        }
        let vw = f32::from(window.viewport_size().width);
        let pulled = self.resize.is_some();
        let slide =
            |n: &str, to: f32| glide(key(("part", n)), to, if pulled { 1. } else { 300. }, 0.);
        let side = slide(
            "side",
            if c.sidebar && vw > 560. {
                c.sidebar_width
            } else {
                0.
            },
        );
        let insp = slide(
            "insp",
            if c.inspector && self.picker.is_none() && vw - c.sidebar_width > 620. {
                c.inspector_width
            } else {
                0.
            },
        );
        let ids: Vec<u64> = self.tabs[self.tab].panes.iter().map(|p| p.id).collect();
        let left = 12. - 10. * (side / 12.).min(1.);
        let room = vw - side - insp - left - 12.;
        let n = ids.len() as f32;
        // the second side pushes the first one aside
        let half = if n > 1. {
            glide_from(key(("half", ids[1])), 0., 1., 320., 0.)
        } else {
            0.
        };
        let second = ((room - 8.) / 2. * half).max(1.);
        let wide = |i: usize| {
            if n < 2. {
                room
            } else if i == 0 {
                room - 8. - second
            } else {
                second
            }
        };
        window.set_window_title(&if self.picker.is_some() {
            "files: choose".to_string()
        } else {
            self.pane().at.title()
        });
        let panes: Vec<AnyElement> = ids
            .iter()
            .enumerate()
            .map(|(k, i)| self.pane_view(*i, wide(k), n > 1., &t, cx))
            .collect();
        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(self.bar(vw - side, &t, cx))
            .children(self.strip(&t, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .pl(px(left))
                    .pr(px(12.))
                    .flex()
                    .gap(px(8.))
                    .children(panes)
                    .when(insp > 8., |d| {
                        d.child(
                            div()
                                .w(px(insp - 8.))
                                .flex_none()
                                .h_full()
                                .relative()
                                .rounded(px(20.))
                                .bg(t.card)
                                .border_1()
                                .border_color(t.line)
                                .child(
                                    div().size_full().overflow_hidden().child(
                                        div()
                                            .h_full()
                                            .w(px(c.inspector_width - 10.))
                                            .child(self.details(true, &t, cx)),
                                    ),
                                )
                                .child(
                                    self.edge("insp-edge", "inspector", insp, &t, cx)
                                        .left(px(-8.)),
                                ),
                        )
                    }),
            )
            .children(self.pick_bar(&t, cx))
            .when(self.picker.is_none() && c.status, |d| {
                d.child(self.status(&t, cx))
            })
            .when(self.picker.is_none() && !c.status, |d| {
                d.child(div().flex_none().h(px(12.)))
            });
        let low = mix(t.bg, t.fg, 0.02);
        div()
            .id("files")
            .size_full()
            .relative()
            .flex()
            .bg(t.panel)
            .text_color(t.fg)
            .font_family(coral::theme::ui_font())
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(13.))
            .line_height(px(18.))
            .track_focus(&self.focus)
            .when(!t.glass, |d| d.bg(low))
            // a breath of the accent under the bar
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
            .on_key_down(cx.listener(Self::key))
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button != Some(MouseButton::Left) {
                    if s.rubber.take().is_some()
                        | s.resize.take().is_some()
                        | s.thumb_drag.take().is_some()
                    {
                        cx.notify()
                    }
                    return;
                }
                if s.rubber.is_some() {
                    s.rub(e, cx)
                }
                if let Some((w, x0, v0)) = s.resize {
                    let d = f32::from(e.position.x) - x0;
                    match w {
                        "sidebar" => {
                            cx.global_mut::<crate::files::Conf>().0.sidebar_width =
                                (v0 + d).clamp(160., 360.)
                        }
                        "inspector" => {
                            cx.global_mut::<crate::files::Conf>().0.inspector_width =
                                (v0 - d).clamp(220., 460.)
                        }
                        "zoom" => {
                            let z = (v0 + d / 90. * 224.).clamp(32., 256.).round();
                            s.pane_mut().look.zoom = z
                        }
                        _ => {}
                    }
                    cx.notify();
                }
                if let Some((id, _)) = s.thumb_drag {
                    s.scroll_to(id, f32::from(e.position.y), cx)
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    if s.rubber.take().is_some_and(|r| r.moved) {
                        s.chosen(cx)
                    }
                    match s.resize.take() {
                        Some(("zoom", ..)) => s.look(|_| {}, cx),
                        Some(_) => set_conf(cx, |_| {}),
                        None => {}
                    }
                    s.thumb_drag = None;
                    cx.notify()
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|s, _, w, cx| s.run(Cmd::Back, w, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|s, _, w, cx| s.run(Cmd::Forward, w, cx)),
            )
            .on_scroll(cx.listener(|s, e: &ScrollEvent, _, cx| {
                if e.modifiers.control {
                    let d = match e.delta {
                        ScrollDelta::Lines(l) => l.y,
                        ScrollDelta::Pixels(p) => f32::from(p.y) / 40.,
                    };
                    if d != 0. {
                        s.zoom(if d > 0. { 12. } else { -12. }, cx)
                    }
                    cx.stop_propagation()
                }
            }))
            .when(side > 0.5, |d| {
                d.child(
                    div()
                        .w(px(side))
                        .h_full()
                        .flex_none()
                        .when(side < c.sidebar_width, |d| d.overflow_hidden())
                        .child(
                            div()
                                .h_full()
                                .w(px(c.sidebar_width))
                                .ml(px(side - c.sidebar_width))
                                .child(self.sidebar(&t, cx)),
                        ),
                )
            })
            .child(main)
            .children(self.path_help(side + 118., &t, cx))
            .children(self.jobs_sheet(&t, cx))
            .child(self.toast_list(&t, cx))
            .children(self.quick_view(window, &t, cx))
            .children(self.dialog_view(window, &t, cx))
            .children(self.question_view(&t, cx))
            .children(self.palette_view(&t, cx))
            .children(coral::menu::view(self, window, &t, cx))
            .children(coral::win::edges(window))
            // the last one to be laid out: by now it is known whether something still moves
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
