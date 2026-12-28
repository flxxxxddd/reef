//! beside a note: what it leads to, what leads to it, its pictures, and what plugins show
use coral::kit::*;
use coral::theme::Theme;
use coral::win::*;
use gpui::prelude::*;
use gpui::*;

use crate::links::{self, Out};
use crate::notes::Notes;
use crate::palette::sign;
use crate::plugins::Command;

fn part(name: &str, sign: &str, t: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(7.))
        .px(px(8.))
        .pt(px(10.))
        .pb(px(3.))
        .child(icon(sign, 14., t.muted))
        .child(label(name, t))
}
fn row(id: impl Into<ElementId>, t: &Theme) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(8.))
        .py(px(5.))
        .rounded(px(10.))
        .cursor_pointer()
        .hover(|d| d.bg(t.control))
}

pub fn view(s: &mut Notes, t: &Theme, cx: &mut Context<Notes>) -> AnyElement {
    let mut v: Vec<AnyElement> = vec![];
    let x = s.index.clone();
    let me = s.path_now().and_then(|p| x.of(&p));
    if let Some(i) = me {
        if !x.back[i].is_empty() {
            v.push(part("LEADS HERE", "arrow-left", t).into_any_element())
        }
        for (k, b) in x.back[i].iter().take(100).enumerate() {
            let (p, line) = (x.paths[b.from].clone(), b.line);
            v.push(
                row(("back", k), t)
                    .debug_selector(move || format!("back-{k}"))
                    .child(one(x.names[b.from].clone()).font_weight(FontWeight::SEMIBOLD))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .line_height(px(16.))
                            .text_color(t.muted)
                            .line_clamp(2)
                            .child(b.text.clone()),
                    )
                    .on_click(
                        cx.listener(move |s, _, w, cx| s.show_note(p.clone(), Some(line), w, cx)),
                    )
                    .into_any_element(),
            )
        }
        if !x.out[i].is_empty() {
            v.push(part("LEADS TO", "arrow-right", t).into_any_element())
        }
        for (k, o) in x.out[i].iter().take(100).enumerate() {
            let (name, there) = match o {
                Out::To(k) => (x.names[*k].clone(), true),
                Out::Missing(n) => (n.clone(), false),
            };
            let o = o.clone();
            let p = match o {
                Out::To(k) => Some(x.paths[k].clone()),
                Out::Missing(_) => None,
            };
            let n = name.clone();
            v.push(
                row(("out", k), t)
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(icon(if there { "note" } else { "plus" }, 14., t.muted))
                    .child(one(name).flex_1().when(!there, |d| d.text_color(t.muted)))
                    .on_click(cx.listener(move |s, _, w, cx| match &p {
                        Some(p) => s.show_note(p.clone(), None, w, cx),
                        None => s.follow_name(&n, "", w, cx),
                    }))
                    .into_any_element(),
            )
        }
        if !x.tags[i].is_empty() {
            v.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(5.))
                    .px(px(6.))
                    .pt(px(10.))
                    .children(x.tags[i].iter().take(30).enumerate().map(|(k, n)| {
                        let q = format!("#{n}");
                        chip(("tag", k), &q.clone(), false, t)
                            .on_click(cx.listener(move |s, _, w, cx| s.look_for(&q, w, cx)))
                    }))
                    .into_any_element(),
            )
        }
    }
    let pictures: Vec<_> = links::links(s.area.read(cx).text())
        .into_iter()
        .filter(|l| {
            l.file()
                && l.to.rsplit_once('.').is_some_and(|(_, e)| {
                    ["png", "jpg", "jpeg", "webp", "gif", "svg", "bmp"]
                        .contains(&e.to_lowercase().as_str())
                })
        })
        .take(12)
        .filter_map(|l| s.file(&l.to))
        // a huge one would hold the window up
        .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.len() < 12 << 20))
        .collect();
    if !pictures.is_empty() {
        v.push(part("PICTURES", "photo", t).into_any_element());
        for (k, p) in pictures.into_iter().enumerate() {
            let q = p.clone();
            v.push(
                row(("picture", k), t)
                    .child(
                        img(p)
                            .w_full()
                            .max_h(px(180.))
                            .object_fit(ObjectFit::Contain),
                    )
                    .on_click(cx.listener(move |s, _, _, cx| {
                        let r = start("xdg-open", &[&q.to_string_lossy()]);
                        if let Err(e) = r {
                            s.wrong(e, cx)
                        }
                    }))
                    .into_any_element(),
            )
        }
    }
    for (k, p) in s.panels.iter().enumerate() {
        v.push(part(&p.title.to_uppercase(), &sign(&p.icon), t).into_any_element());
        for (i, r) in p.rows.iter().enumerate() {
            let (r2, id) = (r.clone(), p.plugin.clone());
            v.push(
                row(ElementId::from(("row", k * 1000 + i)), t)
                    .pl(px(8. + 12. * r.depth as f32))
                    .child(one(r.text.clone()))
                    .when(!r.about.is_empty(), |d| {
                        d.child(soft(r.about.clone(), t).text_size(px(11.)))
                    })
                    .on_click(cx.listener(move |s, _, w, cx| {
                        if let Some((x, arg)) = r2.run.clone() {
                            s.run(
                                Command {
                                    plugin: id.clone(),
                                    id: x,
                                    arg,
                                    title: String::new(),
                                    icon: String::new(),
                                    keys: String::new(),
                                },
                                w,
                                cx,
                            )
                        } else if let Some(n) = &r2.note {
                            s.show_named(n, r2.line, w, cx)
                        }
                    }))
                    .into_any_element(),
            )
        }
    }
    if v.is_empty() {
        v.push(
            soft(
                "Write [[ to link another note. What leads here will stand in this place.",
                t,
            )
            .whitespace_normal()
            .p(px(10.))
            .into_any_element(),
        )
    }
    div()
        .id("aside")
        .w(px(236.))
        .h_full()
        .pr(px(12.))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .children(v)
        .into_any_element()
}
