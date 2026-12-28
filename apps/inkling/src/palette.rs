//! everything that can be done, and every note, by a few letters of its name
use std::rc::Rc;

use coral::input::{Input, InputEvent};
use coral::kit::*;
use coral::theme::Theme;
use coral::win::*;
use gpui::prelude::*;
use gpui::*;

use crate::notes::{Notes, View};

type Do = Rc<dyn Fn(&mut Notes, &mut Window, &mut Context<Notes>)>;

pub struct Palette {
    input: Entity<Input>,
    at: usize,
    scroll: ScrollHandle,
    _sub: Subscription,
}

#[derive(Clone)]
struct Item {
    title: String,
    about: String,
    icon: String,
    keys: String,
    act: Do,
}

pub fn open(s: &mut Notes, w: &mut Window, cx: &mut Context<Notes>) {
    let input = cx.new(|cx| Input::new("", "a command or a note", w, cx));
    let f = input.read(cx).focus.clone();
    let sub = cx.subscribe_in(&input, w, |s, _, e, w, cx| {
        let n = items(s, cx).len();
        let Some(p) = &mut s.palette else { return };
        match e {
            InputEvent::Changed => p.at = 0,
            InputEvent::Up if n > 0 => p.at = (p.at.min(n - 1) + n - 1) % n,
            InputEvent::Down if n > 0 => p.at = (p.at + 1) % n,
            InputEvent::Submit => {
                let at = p.at;
                run(s, at, w, cx)
            }
            InputEvent::Cancel => {
                s.palette = None;
                s.focus_page(w, cx)
            }
            InputEvent::Blur => s.palette = None,
            _ => {}
        }
        if let Some(p) = &s.palette {
            p.scroll.scroll_to_item(p.at)
        }
        cx.notify()
    });
    s.palette = Some(Palette {
        input,
        at: 0,
        scroll: ScrollHandle::new(),
        _sub: sub,
    });
    w.focus(&f, cx);
    // what they offer depends on the notes of now
    s.ask_plugins(cx);
    cx.notify()
}

fn run(s: &mut Notes, i: usize, w: &mut Window, cx: &mut Context<Notes>) {
    let x = items(s, cx).into_iter().nth(i);
    s.palette = None;
    s.focus_page(w, cx);
    if let Some(x) = x {
        (x.act)(s, w, cx)
    }
}

fn items(s: &Notes, cx: &App) -> Vec<Item> {
    let Some(p) = &s.palette else { return vec![] };
    let q = p.input.read(cx).text().to_lowercase();
    let words: Vec<&str> = q.split_whitespace().collect();
    let fits = |t: &str| {
        let t = t.to_lowercase();
        words.iter().all(|w| t.contains(w))
    };
    let item = |title: &str, icon: &str, keys: &str, act: Do| Item {
        title: title.into(),
        about: String::new(),
        icon: icon.into(),
        keys: keys.into(),
        act,
    };
    let to = |v: View| -> Do { Rc::new(move |s, w, cx| s.look_at(v, w, cx)) };
    let mut v = vec![
        item(
            "New note",
            "plus",
            "ctrl n",
            Rc::new(|s, w, cx| s.fresh(w, cx)),
        ),
        item(
            "The graph of all notes",
            "network",
            "ctrl g",
            to(View::Graph),
        ),
        item(
            "The graph near this note",
            "network",
            "",
            Rc::new(|s, w, cx| {
                s.graph.near = true;
                s.look_at(View::Graph, w, cx)
            }),
        ),
        item(
            "Links beside the note",
            "layout-sidebar-right",
            "ctrl l",
            Rc::new(|s, _, cx| {
                s.kept.plain = !s.kept.plain;
                s.kept.write();
                cx.notify()
            }),
        ),
        item("Other machines", "cloud", "", to(View::Sync)),
        item("Plugins", "apps", "", to(View::Plugins)),
        item(
            "Open a folder with notes",
            "folder-open",
            "",
            Rc::new(|s, w, cx| s.choose_folder(w, cx)),
        ),
    ];
    if s.synced() {
        v.push(item(
            "Sync now",
            "refresh",
            "",
            Rc::new(|s, _, cx| s.sync(true, false, cx)),
        ))
    }
    if s.path_now().is_some() {
        v.push(item(
            "Earlier versions of this note",
            "history",
            "",
            to(View::Versions),
        ))
    }
    v.extend(s.commands.iter().map(|c| {
        let c = c.clone();
        Item {
            title: c.title.clone(),
            about: String::new(),
            icon: c.icon.clone(),
            keys: c.keys.replace('-', " "),
            act: Rc::new(move |s, w, cx| s.run(c.clone(), w, cx)),
        }
    }));
    v.retain(|x| fits(&x.title));
    if !words.is_empty() {
        v.extend(s.notes.iter().filter(|n| fits(&n.name)).take(40).map(|n| {
            let p = n.path.clone();
            Item {
                title: n.name.clone(),
                about: n
                    .path
                    .parent()
                    .and_then(|d| d.strip_prefix(&s.dir).ok())
                    .map(|d| d.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                icon: "note".into(),
                keys: String::new(),
                act: Rc::new(move |s, w, cx| s.show_note(p.clone(), None, w, cx)),
            }
        }))
    }
    v
}

pub fn view(s: &mut Notes, w: &Window, t: &Theme, cx: &mut Context<Notes>) -> Option<AnyElement> {
    let v = items(s, cx);
    let p = s.palette.as_ref()?;
    let at = p.at.min(v.len().saturating_sub(1));
    let wide = (f32::from(w.viewport_size().width) - 40.).min(520.);
    let list = div()
        .id("commands")
        .max_h(px(340.))
        .overflow_y_scroll()
        .track_scroll(&p.scroll)
        .flex()
        .flex_col()
        .children(v.iter().enumerate().map(|(i, x)| {
            div()
                .id(("command", i))
                .h(px(36.))
                .flex_none()
                .px(px(10.))
                .rounded(px(10.))
                .flex()
                .items_center()
                .gap(px(10.))
                .cursor_pointer()
                .when(i == at, |d| d.bg(t.accent.alpha(0.2)))
                .hover(|d| d.bg(t.control))
                .child(icon(
                    &sign(&x.icon),
                    16.,
                    if i == at { t.accent } else { t.muted },
                ))
                .child(one(x.title.clone()).flex_1())
                .when(!x.about.is_empty(), |d| d.child(soft(x.about.clone(), t)))
                .when(!x.keys.is_empty(), |d| d.child(keycap(&x.keys, t)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, _, w, cx| {
                        cx.stop_propagation();
                        run(s, i, w, cx)
                    }),
                )
        }));
    let d = sheet(t)
        .w(px(wide))
        .p(px(10.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            field(t)
                .child(icon("search", 15., t.muted))
                .child(p.input.clone()),
        )
        .child(if v.is_empty() {
            soft("nothing is called so", t)
                .p(px(10.))
                .into_any_element()
        } else {
            list.into_any_element()
        });
    Some(
        div()
            .absolute()
            .size_full()
            .top_0()
            .left_0()
            .occlude()
            .flex()
            .justify_center()
            .items_start()
            .pt(px(36.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, w, cx| {
                    s.palette = None;
                    s.focus_page(w, cx)
                }),
            )
            .child(rise("palette", d, 220, t))
            .into_any_element(),
    )
}

/// a plugin may name a picture that we don't have
pub fn sign(n: &str) -> String {
    let there = Assets.load(&format!("{n}.svg")).is_ok_and(|x| x.is_some());
    if there { n.into() } else { "apps".into() }
}
