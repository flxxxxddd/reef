//! the same window as a dialog: open, save, choose a folder. For every program, through the portal
use std::path::PathBuf;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::*;

use crate::apps;
use crate::cmd::Cmd;
use crate::dialogs::Dialog;
use crate::files::{Files, Place, set_mem};
use crate::input::{Input, InputEvent};
use crate::kit::*;
use crate::model::{Entry, plural, split_name};
use crate::theme::Theme;

#[derive(Clone, Debug, PartialEq)]
pub enum Want {
    Open { many: bool },
    Folder { many: bool },
    Save { name: String },
    SaveMany { names: Vec<PathBuf> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    pub name: String,
    pub globs: Vec<String>,
    pub mimes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub options: Vec<(String, String)>,
    pub value: String,
}

#[derive(Clone, Debug)]
pub struct Answer {
    pub paths: Vec<PathBuf>,
    pub filter: Option<Filter>,
    pub choices: Vec<(String, String)>,
}

pub struct Picker {
    pub title: String,
    pub ok: String,
    pub want: Want,
    pub filters: Vec<Filter>,
    pub filter: usize,
    pub choices: Vec<Choice>,
    pub app: String,
    pub name: Option<Entity<Input>>,
    pub reply: Option<Box<dyn FnOnce(Option<Answer>)>>,
}

/// a window that is gone has answered too
impl Drop for Picker {
    fn drop(&mut self) {
        if let Some(r) = self.reply.take() {
            r(None)
        }
    }
}

fn glob(p: &str, n: &str) -> bool {
    crate::search::Query::parse(&format!("\"{}\"", p.to_lowercase()), false, false)
        .words
        .iter()
        .all(|w| w == "*" || star(w, &n.to_lowercase()))
}

/// `*.png`, and `*.[pP][nN][gG]` that gtk makes of it
fn star(p: &str, t: &str) -> bool {
    fn go(p: &[char], t: &[char]) -> bool {
        match p.first() {
            None => t.is_empty(),
            Some('*') => (0..=t.len()).any(|i| go(&p[1..], &t[i..])),
            Some('?') => !t.is_empty() && go(&p[1..], &t[1..]),
            Some('[') if p.contains(&']') => {
                let e = p.iter().position(|c| *c == ']').unwrap();
                !t.is_empty() && p[1..e].contains(&t[0]) && go(&p[e + 1..], &t[1..])
            }
            Some(c) => t.first() == Some(c) && go(&p[1..], &t[1..]),
        }
    }
    go(
        &p.chars().collect::<Vec<_>>(),
        &t.chars().collect::<Vec<_>>(),
    )
}

impl Filter {
    pub fn fits(&self, e: &Entry) -> bool {
        if self.globs.iter().any(|g| glob(g, &e.name)) {
            return true;
        }
        if self.mimes.is_empty() {
            return false;
        }
        let m = apps::mime_by_name(&e.name).unwrap_or_default();
        self.mimes.iter().any(|w| {
            w == "*/*"
                || *w == m
                || w == "application/octet-stream"
                || w.strip_suffix("/*")
                    .is_some_and(|k| m.split('/').next() == Some(k))
                || w == "text/plain" && m.starts_with("text/")
        })
    }
}

impl Picker {
    pub fn folder(ok: &str, reply: Box<dyn FnOnce(Option<Answer>)>) -> Picker {
        Picker {
            title: "choose a folder".into(),
            ok: ok.into(),
            want: Want::Folder { many: false },
            filters: vec![],
            filter: 0,
            choices: vec![],
            app: String::new(),
            name: None,
            reply: Some(reply),
        }
    }
    pub fn many(&self) -> bool {
        matches!(
            self.want,
            Want::Open { many: true } | Want::Folder { many: true }
        )
    }
    pub fn gate(&self) -> Box<dyn Fn(&Entry) -> bool> {
        let folders = matches!(self.want, Want::Folder { .. } | Want::SaveMany { .. });
        let f = self.filters.get(self.filter).cloned();
        Box::new(move |e| e.dir || !folders && f.as_ref().is_none_or(|f| f.fits(e)))
    }
}

impl Files {
    /// the field of the name, when something is saved
    pub fn pick_begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.picker else { return };
        let Want::Save { name } = &p.want else { return };
        let n = name.clone();
        let i = cx.new(|cx| {
            let mut i = Input::new(&n, "name", window, cx);
            i.select(0..split_name(&n).0.len(), cx);
            i
        });
        cx.subscribe_in(&i, window, |s, _, ev, w, cx| match ev {
            InputEvent::Submit => s.pick_accept(w, cx),
            InputEvent::Cancel => s.pick_cancel(w, cx),
            InputEvent::Tab(_) | InputEvent::Down | InputEvent::Up => {
                w.focus(&s.focus, cx);
                if s.pane().cursor.is_none()
                    && !s.pane().order.is_empty()
                    && !matches!(ev, InputEvent::Tab(_))
                {
                    s.select_only(0, cx)
                }
                cx.notify()
            }
            _ => cx.notify(),
        })
        .detach();
        window.focus(&i.read(cx).focus.clone(), cx);
        self.picker.as_mut().unwrap().name = Some(i);
    }

    pub fn pick_name_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.picker.as_ref().and_then(|p| p.name.as_ref()) {
            let f = i.read(cx).focus.clone();
            window.focus(&f, cx)
        }
    }

    /// a chosen file gives its name to what is saved
    pub fn pick_follow(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.picker.as_ref().and_then(|p| p.name.clone()) else {
            return;
        };
        if let [e] = &self.pane().picked()[..]
            && !e.dir
        {
            let n = e.name.clone();
            i.update(cx, |i, cx| i.set(&n, cx))
        }
    }

    pub fn pick_cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(r) = self.picker.as_mut().and_then(|p| p.reply.take()) {
            r(None)
        }
        let _ = cx;
        window.remove_window();
    }

    pub fn pick_accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let v = self.pane().picked();
        let here = self.pane().here();
        let Some(p) = &self.picker else { return };
        let paths: Vec<PathBuf> = match &p.want {
            Want::Open { .. } => {
                if v.is_empty() {
                    return;
                }
                if let [e] = &v[..]
                    && e.dir
                {
                    let d = e.path.clone();
                    self.go(Place::Dir(d), cx);
                    return;
                }
                v.iter()
                    .filter(|e| !e.dir)
                    .map(|e| e.path.clone())
                    .collect()
            }
            Want::Folder { .. } => {
                if v.is_empty() {
                    here.into_iter().collect()
                } else {
                    v.iter().filter(|e| e.dir).map(|e| e.path.clone()).collect()
                }
            }
            Want::Save { .. } => {
                let n = p
                    .name
                    .as_ref()
                    .map(|i| i.read(cx).text().trim().to_string())
                    .unwrap_or_default();
                if n.is_empty() {
                    return;
                }
                // a whole path may be typed too
                let to = if n.starts_with(['/', '~']) {
                    crate::model::expand(&n)
                } else if n.contains('/') {
                    self.say(
                        "a name can't have / in it",
                        "alert-triangle",
                        true,
                        None,
                        cx,
                    );
                    return;
                } else {
                    match here {
                        Some(d) => d.join(&n),
                        None => {
                            self.say("choose a folder first", "folder", false, None, cx);
                            return;
                        }
                    }
                };
                if to.is_dir() {
                    self.go(Place::Dir(to), cx);
                    return;
                }
                if to.parent().is_none_or(|d| !d.is_dir()) {
                    self.say("there is no such folder", "alert-triangle", true, None, cx);
                    return;
                }
                if std::fs::symlink_metadata(&to).is_ok() {
                    let t = to.clone();
                    self.dialog(
                        Dialog::ask(
                            &format!(
                                "replace “{}”?",
                                to.file_name().unwrap_or_default().to_string_lossy()
                            ),
                            "There is a file with this name. What it holds now will be lost.",
                            "replace",
                            true,
                            Rc::new(move |s, w, cx| s.pick_done(vec![t.clone()], w, cx)),
                        ),
                        window,
                        cx,
                    );
                    return;
                }
                vec![to]
            }
            Want::SaveMany { names } => {
                let d = if let [e] = &v[..]
                    && e.dir
                {
                    Some(e.path.clone())
                } else {
                    here
                };
                d.map(|d| {
                    names
                        .iter()
                        .map(|n| crate::ops::free(&d.join(n.file_name().unwrap_or_default())))
                        .collect()
                })
                .unwrap_or_default()
            }
        };
        if !paths.is_empty() {
            self.pick_done(paths, window, cx)
        }
    }

    fn pick_done(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.pane().here();
        let Some(p) = &mut self.picker else { return };
        let a = Answer {
            paths,
            filter: p.filters.get(p.filter).cloned(),
            choices: p
                .choices
                .iter()
                .map(|c| (c.id.clone(), c.value.clone()))
                .collect(),
        };
        let (app, r) = (p.app.clone(), p.reply.take());
        if let Some(d) = dir {
            set_mem(cx, |m| {
                m.dialog_dir.insert(app, d);
            })
        }
        if let Some(r) = r {
            r(Some(a))
        }
        window.remove_window();
    }

    pub fn pick_bar(&mut self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.picker.as_ref()?;
        let v = self.pane().picked();
        let files = v.iter().filter(|e| !e.dir).count();
        let (words, ready) = match &p.want {
            Want::Open { .. } => (
                match &v[..] {
                    [] => p.title.clone(),
                    [e] => e.name.clone(),
                    v => format!("{} chosen", plural(v.len(), "item")),
                },
                files > 0 || v.len() == 1,
            ),
            Want::Folder { .. } | Want::SaveMany { .. } => (
                match &v[..] {
                    [e] => e.name.clone(),
                    [] => self.pane().at.title(),
                    v => plural(v.len(), "folder"),
                },
                true,
            ),
            Want::Save { .. } => (
                String::new(),
                p.name
                    .as_ref()
                    .is_some_and(|i| !i.read(cx).text().trim().is_empty()),
            ),
        };
        let filters = p.filters.clone();
        let now = p.filter;
        let choices = p.choices.clone();
        let (name, ok) = (p.name.clone(), p.ok.clone());
        Some(
            div()
                .flex_none()
                .p(px(12.))
                .flex()
                .flex_col()
                .gap(px(10.))
                .when(!choices.is_empty(), |d| {
                    d.child(div().px(px(6.)).flex().flex_wrap().gap(px(14.)).children(
                        choices.into_iter().enumerate().map(|(i, c)| {
                            let l = div()
                                .text_size(px(12.5))
                                .text_color(t.muted)
                                .child(c.label.clone());
                            if c.options.is_empty() {
                                let on = c.value == "true";
                                div().flex().items_center().gap(px(8.)).child(l).child(
                                    switch(("choice", i), on, t).on_click(cx.listener(
                                        move |s, _, _, cx| {
                                            if let Some(p) = &mut s.picker {
                                                p.choices[i].value = (!on).to_string()
                                            }
                                            cx.notify()
                                        },
                                    )),
                                )
                            } else {
                                let shown = c
                                    .options
                                    .iter()
                                    .find(|o| o.0 == c.value)
                                    .map(|o| o.1.clone())
                                    .unwrap_or_default();
                                let o = c.options.clone();
                                div().flex().items_center().gap(px(8.)).child(l).child(
                                    chip(("choice", i), &shown, false, t)
                                        .child(icon("chevron-down", 12., t.muted))
                                        .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                                            let m = o
                                                .iter()
                                                .map(|(k, n)| {
                                                    let k = k.clone();
                                                    Files::act(
                                                        n.clone(),
                                                        "circle",
                                                        move |s, _, cx| {
                                                            if let Some(p) = &mut s.picker {
                                                                p.choices[i].value = k.clone()
                                                            }
                                                            cx.notify()
                                                        },
                                                    )
                                                })
                                                .collect();
                                            s.show_menu(e.position(), m, w, cx)
                                        })),
                                )
                            }
                        }),
                    ))
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .child(match name {
                            Some(i) => field(t)
                                .flex_1()
                                .h(px(38.))
                                .border_color(t.accent.alpha(0.5))
                                .child(icon("pencil", 15., t.accent))
                                .child(i)
                                .into_any_element(),
                            None => one(words)
                                .flex_1()
                                .pl(px(8.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .into_any_element(),
                        })
                        .child(
                            round("pick-new", "folder-plus", 34., false, t)
                                .tooltip(crate::view::tip(Cmd::NewFolder))
                                .on_click(cx.listener(|s, _, w, cx| s.run(Cmd::NewFolder, w, cx))),
                        )
                        .when(!filters.is_empty(), |d| {
                            let n = filters.get(now).map(|f| f.name.clone()).unwrap_or_default();
                            d.child(
                                chip("filter", &n, false, t)
                                    .h(px(34.))
                                    .max_w(px(230.))
                                    .overflow_hidden()
                                    .child(icon("chevron-down", 12., t.muted))
                                    .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                                        let m = filters
                                            .iter()
                                            .enumerate()
                                            .map(|(i, f)| {
                                                let mut it = Files::act(
                                                    f.name.clone(),
                                                    "filter",
                                                    move |s, _, cx| {
                                                        if let Some(p) = &mut s.picker {
                                                            p.filter = i
                                                        }
                                                        s.arrange_all(cx)
                                                    },
                                                );
                                                if let crate::files::MenuItem::Do { on, .. } =
                                                    &mut it
                                                {
                                                    *on = Some(i == now)
                                                }
                                                it
                                            })
                                            .collect();
                                        s.show_menu(e.position(), m, w, cx)
                                    })),
                            )
                        })
                        .child(
                            button("pick-no", "cancel", false, false, t)
                                .on_click(cx.listener(|s, _, w, cx| s.pick_cancel(w, cx))),
                        )
                        .child(
                            button("pick-yes", &ok, true, false, t)
                                .when(!ready, |d| d.opacity(0.45))
                                .on_click(cx.listener(|s, _, w, cx| s.pick_accept(w, cx))),
                        ),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    #[test]
    fn globs() {
        assert!(
            glob("*.png", "A.PNG")
                && !glob("*.png", "a.jpg")
                && glob("*.[jJ][pP][gG]", "x.JPG")
                && glob("*", "any")
                && glob("*.tar.gz", "my file.tar.gz")
        );
    }
}
