//! fonts: how they look, which are here, and new ones
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use coral::input::{Input, InputEvent};
use coral::kit::*;
use coral::model::{plural, tilde};
use coral::motion::{key, warm};
use coral::theme::{Theme, mix};
use coral::trash;
use coral::win::*;
use gpui::prelude::*;
use gpui::*;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Face {
    pub style: String,
    pub file: PathBuf,
    pub weight: f32,
    pub slant: bool,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Family {
    pub name: String,
    pub faces: Vec<Face>,
    pub mono: bool,
    pub cyrillic: bool,
}

const FORM: &str = "%{family[0]}\t%{style[0]}\t%{file}\t%{spacing}\t%{weight}\t%{slant}\t%{lang}\n";

/// fontconfig counts the weight in its own way
fn weight(w: f32) -> f32 {
    const T: [(f32, f32); 9] = [
        (0., 100.),
        (40., 200.),
        (50., 300.),
        (80., 400.),
        (100., 500.),
        (180., 600.),
        (200., 700.),
        (205., 800.),
        (210., 900.),
    ];
    T.iter()
        .min_by(|a, b| (a.0 - w).abs().total_cmp(&(b.0 - w).abs()))
        .unwrap()
        .1
}

pub fn families(t: &str) -> Vec<Family> {
    let mut m: std::collections::BTreeMap<String, Family> = Default::default();
    for l in t.lines() {
        let v: Vec<&str> = l.split('\t').collect();
        let [name, style, file, spacing, w, slant, lang] = v[..] else {
            continue;
        };
        if name.is_empty() || name.starts_with('.') {
            continue;
        }
        let f = m.entry(name.to_lowercase()).or_insert_with(|| Family {
            name: name.into(),
            ..Family::default()
        });
        f.mono |= spacing.parse::<i32>().is_ok_and(|s| s >= 90);
        f.cyrillic |= lang.split('|').any(|l| l == "ru");
        let x = Face {
            style: style.into(),
            file: file.into(),
            weight: weight(
                w.trim_start_matches('[')
                    .split(' ')
                    .next()
                    .unwrap_or("80")
                    .parse()
                    .unwrap_or(80.),
            ),
            slant: slant.parse::<i32>().unwrap_or(0) > 0,
        };
        if !f.faces.iter().any(|y| y.style == x.style) {
            f.faces.push(x)
        }
    }
    let mut v: Vec<Family> = m.into_values().collect();
    for f in &mut v {
        f.faces.sort_by(|a, b| {
            (a.slant, a.weight)
                .partial_cmp(&(b.slant, b.weight))
                .unwrap()
        })
    }
    v
}

fn own() -> PathBuf {
    trash::data_home().join("fonts")
}

pub struct Fonts {
    core: Core<Fonts>,
    all: Arc<Vec<Family>>,
    find: Entity<Input>,
    words: Entity<Input>,
    size: f32,
    kind: usize,
    one: Option<Family>,
    new: Option<PathBuf>,
    scroll: UniformListScrollHandle,
    _subs: Vec<Subscription>,
}

impl Win for Fonts {
    const TITLE: &'static str = "scrimshaw";
    const ICON: &'static str = "typography";
    fn core(&mut self) -> &mut Core<Self> {
        &mut self.core
    }
    fn key(
        &mut self,
        k: &str,
        m: Modifiers,
        typing: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if m.control && k == "f" {
            let f = self.find.read(cx).focus.clone();
            w.focus(&f, cx);
            return true;
        }
        if k == "escape" && !typing && self.one.take().is_some() {
            self.new = None;
            cx.notify();
            return true;
        }
        if m.control && matches!(k, "=" | "+" | "-") {
            self.size = (self.size + if k == "-" { -3. } else { 3. }).clamp(12., 90.);
            cx.notify();
            return true;
        }
        false
    }
}

impl Fonts {
    pub fn new(p: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Fonts {
        let find = cx.new(|cx| Input::new("", "find a font", window, cx));
        let words = cx.new(|cx| {
            Input::new(
                "",
                "The quick brown fox jumps over the lazy dog 123",
                window,
                cx,
            )
        });
        let subs = [&find, &words]
            .map(|i| {
                cx.subscribe_in(i, window, |s, _, e, w, cx| {
                    if matches!(e, InputEvent::Cancel | InputEvent::Submit) {
                        let f = s.core.focus.clone();
                        w.focus(&f, cx)
                    }
                    cx.notify()
                })
            })
            .into();
        let mut s = Fonts {
            core: Core::new(window, cx),
            all: Arc::default(),
            find,
            words,
            size: 26.,
            kind: 0,
            one: None,
            new: None,
            scroll: UniformListScrollHandle::new(),
            _subs: subs,
        };
        s.read(cx);
        if let Some(p) = p {
            s.open(p, cx)
        }
        s
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        later(
            cx,
            || told_by("fc-list", &["--format", FORM], "").map(|t| families(&t)),
            |s, r, cx| match r {
                Ok(v) => {
                    if let Some(o) = &s.one
                        && s.new.is_none()
                    {
                        s.one = v.iter().find(|f| f.name == o.name).cloned()
                    }
                    s.all = Arc::new(v)
                }
                Err(e) => s.wrong(e, cx),
            },
        )
    }

    /// a file that may not be installed yet
    fn open(&mut self, p: PathBuf, cx: &mut Context<Self>) {
        let q = p.clone();
        later(
            cx,
            move || {
                let b = std::fs::read(&q).map_err(|e| e.to_string())?;
                let t = told_by("fc-scan", &["--format", FORM, &q.display().to_string()], "")?;
                Ok::<_, String>((b, families(&t)))
            },
            move |s, r, cx| match r {
                Ok((b, v)) if !v.is_empty() => {
                    if let Err(e) = cx.text_system().add_fonts(vec![Cow::Owned(b)]) {
                        s.wrong(e.to_string(), cx);
                        return;
                    }
                    s.one = v.into_iter().next();
                    s.new = Some(p)
                }
                Ok(_) => s.wrong("this is not a font", cx),
                Err(e) => s.wrong(e, cx),
            },
        );
    }

    fn install(&mut self, v: Vec<PathBuf>, cx: &mut Context<Self>) {
        later(
            cx,
            move || {
                let d = own();
                std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
                for p in &v {
                    let to = d.join(p.file_name().ok_or("no name")?);
                    if to.exists() {
                        return Err("it is installed already".to_string());
                    }
                    std::fs::copy(p, to).map_err(|e| e.to_string())?;
                }
                told_by("fc-cache", &[&d.display().to_string()], "")
            },
            |s, r, cx| match r {
                Ok(_) => {
                    s.new = None;
                    s.say(
                        "installed, programs see it after they start again",
                        "check",
                        cx,
                    );
                    s.read(cx)
                }
                Err(e) => s.wrong(e, cx),
            },
        );
    }

    fn remove(&mut self, f: Family, cx: &mut Context<Self>) {
        self.ask(
            &format!("remove “{}”?", f.name),
            "Its files go to the trash.",
            "remove",
            true,
            move |s, _, cx| {
                let v: std::collections::BTreeSet<PathBuf> =
                    f.faces.iter().map(|x| x.file.clone()).collect();
                later(
                    cx,
                    move || {
                        for p in v {
                            trash::trash(&p).map_err(|e| e.to_string())?;
                        }
                        told_by("fc-cache", &[&own().display().to_string()], "")
                    },
                    |s, r, cx| {
                        match r {
                            Ok(_) => {
                                s.one = None;
                                s.say("in the trash", "trash", cx)
                            }
                            Err(e) => s.wrong(e, cx),
                        }
                        s.read(cx)
                    },
                );
                s.new = None
            },
            cx,
        );
    }

    fn sample(&self, cx: &App) -> String {
        let t = self.words.read(cx).text();
        if t.trim().is_empty() {
            "The quick brown fox jumps over the lazy dog 123".into()
        } else {
            t.into()
        }
    }

    fn list_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let q = self.find.read(cx).text().trim().to_lowercase();
        let mine = own();
        let k = self.kind;
        let v: Vec<Family> = self
            .all
            .iter()
            .filter(|f| {
                (q.is_empty() || f.name.to_lowercase().contains(&q))
                    && match k {
                        1 => f.cyrillic,
                        2 => f.mono,
                        3 => f.faces.iter().any(|x| x.file.starts_with(&mine)),
                        _ => true,
                    }
            })
            .cloned()
            .collect();
        let (n, th, size, text) = (v.len(), t.clone(), self.size, self.sample(cx));
        if n == 0 {
            return div()
                .p(px(26.))
                .child(soft(
                    if self.all.is_empty() {
                        "looking…"
                    } else {
                        "no such fonts"
                    },
                    t,
                ))
                .into_any_element();
        }
        let high = size * 1.5 + 50.;
        uniform_list(
            "fonts",
            n,
            cx.processor(move |_, r: std::ops::Range<usize>, _, cx| {
                r.map(|i| {
                    let (f, t) = (&v[i], &th);
                    let k = key(("font", &f.name));
                    let g = f.clone();
                    div()
                        .h(px(high))
                        .w_full()
                        .px(px(18.))
                        .child(
                            warmed(
                                div()
                                    .id(("font", i))
                                    .debug_selector(move || format!("font-{i}")),
                                k,
                            )
                            .h(px(high - 8.))
                            .px(px(18.))
                            .rounded(px(16.))
                            .bg(mix(t.card, t.control, warm(k)))
                            .border_1()
                            .border_color(t.line)
                            .cursor_pointer()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .overflow_hidden()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.))
                                    .child(
                                        one(f.name.clone())
                                            .text_size(px(12.5))
                                            .text_color(t.accent),
                                    )
                                    .child(soft(plural(f.faces.len(), "style"), t)),
                            )
                            .child(
                                one(text.clone())
                                    .font_family(f.name.clone())
                                    .text_size(px(size))
                                    .line_height(px(size * 1.45)),
                            )
                            .on_click(cx.listener(
                                move |s, _, _, cx| {
                                    s.one = Some(g.clone());
                                    s.new = None;
                                    cx.notify()
                                },
                            )),
                        )
                        .into_any_element()
                })
                .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full()
        .into_any_element()
    }

    fn one_view(&mut self, f: Family, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let text = self.sample(cx);
        let mine = f.faces.iter().all(|x| x.file.starts_with(own()));
        let dress = |d: Div, x: &Face| {
            d.font_family(f.name.clone())
                .font_weight(FontWeight(x.weight))
                .when(x.slant, |d| d.italic())
        };
        let normal = f
            .faces
            .iter()
            .find(|x| x.weight == 400. && !x.slant)
            .or(f.faces.first())
            .cloned()
            .unwrap_or_default();
        let file = normal.file.clone();
        let g = f.clone();
        let new = self.new.clone();
        div()
            .id("one")
            .size_full()
            .overflow_y_scroll()
            .px(px(24.))
            .pb(px(24.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(chip("one-back", "back", false, t).on_click(cx.listener(
                        |s, _, _, cx| {
                            s.one = None;
                            s.new = None;
                            cx.notify()
                        },
                    )))
                    .child(bold(f.name.clone(), 20.).flex_1())
                    .child(
                        button("name", "copy the name", false, false, t).on_click(cx.listener({
                            let n = f.name.clone();
                            move |s, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(n.clone()));
                                s.say("in the clipboard", "copy", cx)
                            }
                        })),
                    )
                    .map(|d| match new {
                        Some(p) => d.child(button("install", "install", true, false, t).on_click(
                            cx.listener(move |s, _, _, cx| s.install(vec![p.clone()], cx)),
                        )),
                        None if mine => d.child(
                            button("remove", "remove", false, true, t)
                                .on_click(cx.listener(move |s, _, _, cx| s.remove(g.clone(), cx))),
                        ),
                        None => d,
                    }),
            )
            .child(
                card(t)
                    .flex_none()
                    .p(px(22.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children([54f32, 34., 22., 15.].map(|s| {
                        dress(div(), &normal)
                            .text_size(px(s))
                            .line_height(px(s * 1.35))
                            .child(text.clone())
                    })),
            )
            .child(
                dress(card(t).flex_none().p(px(22.)), &normal)
                    .text_size(px(25.))
                    .line_height(px(37.))
                    .child("АБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯ абвгдеёжзийклмнопрстуфхцчшщъыьэюя")
                    .child(div().child("ABCDEFGHIJKLMNOPQRSTUVWXYZ abcdefghijklmnopqrstuvwxyz"))
                    .child(div().child("0123456789 .,:;!?—«»“”()[]{}@#$%&*+=/€₽")),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label("styles", t).text_color(t.accent))
                    .child(card(t).flex().flex_col().children(f.faces.iter().map(|x| {
                        div()
                            .min_h(px(56.))
                            .px(px(20.))
                            .py(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(16.))
                            .child(soft(x.style.clone(), t).w(px(130.)).flex_none())
                            .child(
                                dress(one(text.clone()).flex_1(), x)
                                    .text_size(px(21.))
                                    .line_height(px(32.)),
                            )
                    }))),
            )
            .child(soft(tilde(&file), t).flex_none())
            .into_any_element()
    }
}

impl Render for Fonts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = begin(self, window, cx);
        let main = match self.one.clone() {
            Some(f) => self.one_view(f, &t, cx),
            None => self.list_view(&t, cx),
        };
        let top = div()
            .flex_none()
            .px(px(18.))
            .pb(px(12.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                field(&t)
                    .flex_1()
                    .child(icon("pencil", 15., t.muted))
                    .child(self.words.clone()),
            )
            .child(
                round("less", "minus", 32., false, &t).on_click(cx.listener(|s, _, _, cx| {
                    s.size = (s.size - 4.).max(12.);
                    cx.notify()
                })),
            )
            .child(
                round("more", "plus", 32., false, &t).on_click(cx.listener(|s, _, _, cx| {
                    s.size = (s.size + 4.).min(90.);
                    cx.notify()
                })),
            );
        let glow = t.accent.alpha(0.16);
        let font = |p: &Path| {
            matches!(
                coral::model::ext(&p.to_string_lossy()).as_str(),
                "ttf" | "otf" | "ttc" | "otc" | "woff2" | "woff"
            )
        };
        let body = div()
            .id("drop")
            .size_full()
            .flex()
            .flex_col()
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(glow))
            .on_drop(cx.listener(move |s, d: &ExternalPaths, _, cx| {
                let v: Vec<PathBuf> = d.paths().iter().filter(|p| font(p)).cloned().collect();
                match v.len() {
                    0 => s.wrong("these are not fonts", cx),
                    1 => s.open(v[0].clone(), cx),
                    _ => s.install(v, cx),
                }
            }))
            .child(top)
            .child(div().flex_1().min_h_0().child(main));
        let head = Header::Tabs {
            left: vec![],
            tabs: tabs(
                "kind",
                &["all", "cyrillic", "even", "mine"],
                self.kind,
                76.,
                &t,
                cx,
                |s, i, _, _| {
                    s.kind = i;
                    s.one = None;
                    s.new = None;
                    s.scroll.scroll_to_item(0, ScrollStrategy::Top)
                },
            ),
            right: vec![
                div()
                    .w(px(190.))
                    .child(
                        field(&t)
                            .h(px(34.))
                            .child(icon("search", 15., t.muted))
                            .child(self.find.clone()),
                    )
                    .into_any_element(),
            ],
        };
        frame(self, Self::TITLE, head, body, window, &t, cx)
    }
}

#[cfg(test)]
impl Fonts {
    pub fn state(&self) -> (usize, Option<String>, bool) {
        (
            self.all.len(),
            self.one.as_ref().map(|f| f.name.clone()),
            self.new.is_some(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    #[test]
    fn lists() {
        let v = families(
            "Mono X\tBold\t/a\t100\t200\t0\ten|ru\nMono X\tRegular\t/b\t100\t80\t0\ten\nMono X\tItalic\t/c\t\t80\t100\ten\n.Hidden\tx\t/d\t\t80\t0\t\nbad\n",
        );
        assert_eq!((v.len(), v[0].mono, v[0].cyrillic), (1, true, true));
        assert_eq!(
            v[0].faces
                .iter()
                .map(|f| (f.style.as_str(), f.weight))
                .collect::<Vec<_>>(),
            [("Regular", 400.), ("Bold", 700.), ("Italic", 400.)]
        );
    }
}
