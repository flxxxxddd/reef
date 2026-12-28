//! the pages that are no notes: plugins, other machines, earlier versions
use coral::kit::*;
use coral::model::{date_full, plural, tilde};
use coral::theme::Theme;
use coral::win::*;
use gpui::prelude::*;
use gpui::*;

use crate::notes::{Notes, View};
use crate::palette::sign;
use crate::sync as machines;

fn page(id: &'static str, title: &str, about: &str, t: &Theme) -> Stateful<Div> {
    div()
        .id(id)
        .size_full()
        .overflow_y_scroll()
        .px(px(30.))
        .py(px(22.))
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(bold(title.to_string(), 22.).line_height(px(30.)))
        .child(words(about, t))
}
/// more than one line of them
fn words(s: &str, t: &Theme) -> Div {
    div()
        .flex_none()
        .text_size(px(12.5))
        .text_color(t.muted)
        .child(s.to_string())
}

pub fn plugins(s: &mut Notes, t: &Theme, cx: &mut Context<Notes>) -> AnyElement {
    let mut d = page(
        "plugins",
        "Plugins",
        "Small scripts that add commands (ctrl k) and things beside the note. They see the notes and nothing else: no other files, no network, no programs.",
        t,
    );
    for (i, p) in s.plugins.iter().enumerate() {
        let on = s.plugin_on(&p.id) && p.bad.is_none();
        let bad = p.bad.clone().or_else(|| s.bad.get(&p.id).cloned());
        let (a, b, c) = (p.id.clone(), p.id.clone(), p.from.clone());
        let version = if p.about.version.is_empty() {
            String::new()
        } else {
            format!("  {}", p.about.version)
        };
        d = d.child(
            div()
                .flex_none()
                .p(px(14.))
                .rounded(px(14.))
                .bg(t.control.alpha(0.5))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(icon(
                    &sign(&p.about.icon),
                    20.,
                    if on { t.accent } else { t.muted },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(bold(format!("{}{version}", p.about.name), 13.5))
                        .child(words(&p.about.about, t))
                        .when_some(p.from.clone(), |d, f| {
                            d.child(soft(machines::shown(&f), t).text_size(px(11.)))
                        })
                        .when_some(bad, |d, e| {
                            d.child(div().text_size(px(12.)).text_color(t.danger).child(e))
                        }),
                )
                .when(p.dir.is_some(), |d| {
                    d.when_some(c, |d, from| {
                        d.child(round(("again", i), "refresh", 32., false, t).on_click(
                            cx.listener(move |s, _, _, cx| s.add_plugin(from.clone(), cx)),
                        ))
                    })
                    .child(
                        round(("drop", i), "trash", 32., false, t)
                            .on_click(cx.listener(move |s, _, _, cx| s.drop_plugin(&b, cx))),
                    )
                })
                .child(
                    switch(("plugin", i), on, t)
                        .debug_selector(move || format!("plugin-{i}"))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            let on = !s.plugin_on(&a);
                            s.turn_plugin(&a, on, cx)
                        })),
                ),
        )
    }
    d.child(
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .pt(px(8.))
            .child(
                field(t)
                    .flex_1()
                    .child(icon("plus", 15., t.muted))
                    .child(s.source.clone()),
            )
            .child(
                button("add", "add", true, false, t).on_click(cx.listener(|s, _, _, cx| {
                    let from = s.source.read(cx).text().to_string();
                    s.add_plugin(from, cx)
                })),
            ),
    )
    .child(
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                button("own", "open their folder", false, false, t).on_click(cx.listener(
                    |s, _, _, cx| {
                        let d = crate::plugins::home();
                        std::fs::create_dir_all(&d).ok();
                        if let Err(e) = start("xdg-open", &[&d.to_string_lossy()]) {
                            s.wrong(e, cx)
                        }
                    },
                )),
            )
            .child(
                button("reload", "read them again", false, false, t)
                    .on_click(cx.listener(|s, _, _, cx| s.load_plugins(cx))),
            ),
    )
    .into_any_element()
}

pub fn sync(s: &mut Notes, t: &Theme, cx: &mut Context<Notes>) -> AnyElement {
    let (on, x) = (s.synced(), s.step.state.clone());
    let how = if s.step.busy {
        "at work…".to_string()
    } else if let Some(e) = &s.step.trouble {
        e.clone()
    } else if !on {
        "off".into()
    } else {
        let when = x.last.map_or("never".into(), date_full);
        match &x.address {
            Some(a) => format!(
                "in step with {}, the last version: {when}",
                machines::shown(a)
            ),
            None => format!("versions are kept on this machine, the last one: {when}"),
        }
    };
    let bad = s.step.trouble.is_some() && !s.step.busy;
    page(
        "sync",
        "Other machines",
        "The notes go to a git repository of yours, on any server, and from there to your other machines. Give the same address on each of them. When a note was changed on two machines at once, both versions stay. Without an address only the earlier versions are kept, here.",
        t,
    )
    .child(
        div()
            .flex_none()
            .p(px(14.))
            .rounded(px(14.))
            .bg(t.control.alpha(0.5))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(icon(
                if bad { "alert-triangle" } else { "cloud" },
                20.,
                if bad {
                    t.danger
                } else if on {
                    t.accent
                } else {
                    t.muted
                },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(bold(tilde(&s.dir), 13.5))
                    .child(words(&how, t)),
            )
            .when(on, |d| {
                d.child(
                    button("now", "sync now", true, false, t)
                        .on_click(cx.listener(|s, _, _, cx| s.sync(true, false, cx))),
                )
            }),
    )
    .child(
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(field(t).flex_1().child(icon("link", 15., t.muted)).child(s.address.clone()))
            .child(
                button("begin", if on { "use it" } else { "turn on" }, !on, false, t)
                    .on_click(cx.listener(|s, _, _, cx| s.begin_sync(cx))),
            )
            .when(on, |d| {
                d.child(
                    button("end", "turn off", false, false, t)
                        .on_click(cx.listener(|s, _, _, cx| s.end_sync(cx))),
                )
            }),
    )
    .when(machines::syncthing(&s.dir), |d| {
        d.child(words(
            "Syncthing takes care of this folder already. That works too: changes from outside are seen at once.",
            t,
        ))
    })
    .into_any_element()
}

pub fn versions(s: &mut Notes, t: &Theme, cx: &mut Context<Notes>) -> AnyElement {
    let name = s.now().map(|n| n.name.clone()).unwrap_or_default();
    if s.versions.is_empty() {
        let kept = s.step.state.repo;
        return page(
            "versions",
            &name,
            if kept {
                "There is no earlier version of this note yet."
            } else {
                "No versions are kept in this folder. Turn it on for your other machines, or without an address only for this one."
            },
            t,
        )
        .when(!kept, |d| {
            d.child(
                div().flex().child(
                    button("to-machines", "other machines", true, false, t)
                        .on_click(cx.listener(|s, _, w, cx| s.look_at(View::Sync, w, cx))),
                ),
            )
        })
        .into_any_element();
    }
    let (at, text) = s.version.clone().unwrap_or((0, String::new()));
    div()
        .size_full()
        .flex()
        .child(
            div()
                .id("versions")
                .w(px(210.))
                .flex_none()
                .h_full()
                .overflow_y_scroll()
                .p(px(12.))
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(soft(plural(s.versions.len(), "version"), t).p(px(6.)))
                .children(s.versions.iter().enumerate().map(|(i, v)| {
                    side_row(("version", i), "history", date_full(v.at), i == at, t)
                        .on_click(cx.listener(move |s, _, _, cx| s.show_version(i, cx)))
                })),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .px(px(20.))
                        .pt(px(16.))
                        .pb(px(8.))
                        .child(bold(name, 18.).flex_1())
                        .child(
                            button("restore", "bring it back", true, false, t)
                                .on_click(cx.listener(|s, _, w, cx| s.restore(w, cx))),
                        ),
                )
                .child(
                    div()
                        .id("then")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px(px(20.))
                        .pb(px(20.))
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .child(text),
                ),
        )
        .into_any_element()
}
