//! calculator: qalculate counts, with units and money; what was counted stays
use std::path::PathBuf;
use std::time::Duration;

use coral::input::{Input, InputEvent};
use coral::kit::*;
use coral::motion::{glide_from, key, squeeze, warm};
use coral::store;
use coral::theme::{Theme, mix};
use coral::win::*;
use gpui::prelude::*;
use gpui::*;
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    past: Vec<(String, String)>,
}
fn kept_file() -> PathBuf {
    store::state_dir("abacus").join("past.json")
}

/// the way people write it: a comma for a point, and some words of russian
pub fn plain(q: &str) -> String {
    let mut s: String = format!(" {} ", q.to_lowercase())
        .replace('×', "*")
        .replace('÷', "/")
        .replace('−', "-")
        .replace(['\u{a0}', '\u{202f}'], " ");
    if !s.contains('(') {
        let c: Vec<char> = s.chars().collect();
        s = c
            .iter()
            .enumerate()
            .map(|(i, x)| {
                if *x == ','
                    && i > 0
                    && c[i - 1].is_ascii_digit()
                    && c.get(i + 1).is_some_and(char::is_ascii_digit)
                {
                    '.'
                } else {
                    *x
                }
            })
            .collect()
    }
    for (a, b) in [
        ("₽", " rub "),
        ("€", " eur "),
        ("$", " usd "),
        (" в ", " to "),
        (" процентов от ", "% * "),
        ("% от ", "% * "),
        ("% of ", "% * "),
    ] {
        s = s.replace(a, b)
    }
    let w = |x: &str| {
        match x {
            "руб" | "рублей" | "рубли" | "рубля" | "рублях" | "рубль" => {
                "rub"
            }
            "доллар" | "доллары" | "долларов" | "доллара" | "долларах" => {
                "usd"
            }
            "евро" => "eur",
            "юаней" | "юани" | "юань" => "cny",
            "тенге" => "kzt",
            "см" => "cm",
            "мм" => "mm",
            "м" => "m",
            "км" => "km",
            "кг" => "kg",
            "г" => "g",
            "л" => "liter",
            "мл" => "ml",
            "дюйм" | "дюймов" | "дюйма" | "дюймы" => "inch",
            "миль" | "мили" | "миля" => "mile",
            "фунтов" | "фунты" | "фунт" => "lb",
            "час" | "часа" | "часов" | "часы" => "hour",
            "мин" | "минут" | "минуты" => "minute",
            "сек" | "секунд" => "second",
            "дней" | "дня" | "день" => "day",
            x => return x.to_string(),
        }
        .to_string()
    };
    // letters right behind a number are a word too: 5км
    let mut o = String::new();
    let mut last = ' ';
    for c in s.chars() {
        if c.is_alphabetic() && !c.is_ascii() && last.is_ascii_digit() {
            o.push(' ')
        }
        o.push(c);
        last = c
    }
    o.split_whitespace().map(w).collect::<Vec<_>>().join(" ")
}

fn count(q: &str) -> Option<String> {
    let t = told_by("qalc", &["-t", "-m", "2500", "--", &plain(q)], "").ok()?;
    let l = t
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())?
        .trim()
        .to_string();
    (!l.starts_with("error") && !l.starts_with("warning") && !l.is_empty()).then_some(l)
}

const KEYS: [&str; 24] = [
    "C", "(", ")", "÷", "√", "7", "8", "9", "×", "^", "4", "5", "6", "−", "%", "1", "2", "3", "+",
    "π", "⌫", "0", ".", "=",
];

pub struct Calc {
    core: Core<Calc>,
    line: Entity<Input>,
    now: Option<String>,
    turn: u64,
    kept: Kept,
    _subs: Vec<Subscription>,
}

impl Win for Calc {
    const TITLE: &'static str = "abacus";
    const ICON: &'static str = "calculator";
    fn core(&mut self) -> &mut Core<Self> {
        &mut self.core
    }
}

impl Calc {
    pub fn new(q: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Calc {
        let line = cx.new(|cx| {
            Input::new(
                q.as_deref().unwrap_or(""),
                "2 + 2, 100 usd to rub, 5 miles to km",
                window,
                cx,
            )
        });
        let sub = cx.subscribe_in(&line, window, |s, _, e, w, cx| match e {
            InputEvent::Changed => s.think(cx),
            InputEvent::Submit => s.done(cx),
            InputEvent::Up => {
                if let Some(x) = s.kept.past.last().map(|x| x.0.clone()) {
                    s.line.update(cx, |i, cx| i.set(&x, cx));
                    s.think(cx)
                }
            }
            InputEvent::Cancel => {
                if s.line.read(cx).text().is_empty() {
                    s.shut(w, cx)
                } else {
                    s.line.update(cx, |i, cx| i.set("", cx));
                    s.think(cx)
                }
            }
            _ => {}
        });
        let mut s = Calc {
            core: Core::new(window, cx),
            line,
            now: None,
            turn: 0,
            kept: store::read(&kept_file()),
            _subs: vec![sub],
        };
        let f = s.line.read(cx).focus.clone();
        window.focus(&f, cx);
        s.think(cx);
        // the money of today, once in a day
        let rates = coral::trash::data_home().join("qalculate/eurofxref-daily.xml");
        let old = std::fs::metadata(rates)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| m.elapsed().ok())
            .is_none_or(|e| e > Duration::from_secs(86400));
        if old && !cfg!(test) {
            later(
                cx,
                || told_by("qalc", &["-e", "-t", "--", "1 eur to usd"], ""),
                |s, _, cx| s.think(cx),
            )
        }
        s
    }

    fn think(&mut self, cx: &mut Context<Self>) {
        self.turn += 1;
        let (n, q) = (self.turn, self.line.read(cx).text().trim().to_string());
        if q.is_empty() {
            self.now = None;
            cx.notify();
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            if !this.read_with(cx, |s, _| s.turn == n).unwrap_or(false) {
                return;
            }
            let r = coral::off({
                let q = q.clone();
                move || count(&q)
            })
            .await;
            this.update(cx, |s, cx| {
                if s.turn == n {
                    s.now = r.filter(|r| *r != q);
                    cx.notify()
                }
            })
            .ok();
        })
        .detach();
    }

    fn done(&mut self, cx: &mut Context<Self>) {
        let q = self.line.read(cx).text().trim().to_string();
        if q.is_empty() {
            return;
        }
        later(
            cx,
            {
                let q = q.clone();
                move || count(&q)
            },
            move |s, r, cx| {
                let Some(r) = r else {
                    s.wrong("this can't be counted", cx);
                    return;
                };
                if s.kept.past.last().is_none_or(|p| p.0 != q) {
                    s.kept.past.push((q, r.clone()))
                }
                if s.kept.past.len() > 200 {
                    s.kept.past.remove(0);
                }
                store::write(&kept_file(), &s.kept);
                s.line.update(cx, |i, cx| i.set(&r, cx));
                s.now = None;
                s.turn += 1;
            },
        );
    }

    fn press(&mut self, k: &str, w: &mut Window, cx: &mut Context<Self>) {
        let f = self.line.read(cx).focus.clone();
        w.focus(&f, cx);
        match k {
            "=" => {
                self.done(cx);
                return;
            }
            "C" => self.line.update(cx, |i, cx| i.set("", cx)),
            "⌫" => {
                let mut t = self.line.read(cx).text().to_string();
                t.pop();
                self.line.update(cx, |i, cx| i.set(&t, cx))
            }
            k => {
                let k = match k {
                    "√" => "sqrt(",
                    "π" => "pi",
                    k => k,
                }
                .to_string();
                self.line.update(cx, |i, cx| i.push(&k, cx))
            }
        }
        self.think(cx);
    }
}

impl Render for Calc {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t: Theme = begin(self, window, cx);
        let past = div()
            .id("past")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(20.))
            .flex()
            .flex_col()
            .children(
                self.kept
                    .past
                    .iter()
                    .enumerate()
                    .rev()
                    .take(60)
                    .map(|(i, (q, r))| {
                        let k = key(("past", i));
                        let (a, b) = (r.clone(), q.clone());
                        let come = glide_from(k, 0., 1., 300., 1.);
                        warmed(div().id(("past", i)), k)
                            .flex_none()
                            .px(px(10.))
                            .py(px(6.))
                            .rounded(px(12.))
                            .bg(faint(t.control, warm(k)))
                            .opacity(come.clamp(0., 1.))
                            .cursor_pointer()
                            .flex()
                            .flex_col()
                            .items_end()
                            .child(
                                one(q.clone())
                                    .max_w_full()
                                    .text_size(px(12.))
                                    .text_color(t.muted),
                            )
                            .child(
                                one(r.clone())
                                    .max_w_full()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.line.update(cx, |i, cx| i.push(&a, cx))
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |s, _, _, cx| {
                                    s.line.update(cx, |i, cx| i.set(&b, cx));
                                    s.think(cx)
                                }),
                            )
                    }),
            );
        let now = self.now.clone();
        let show = div().flex_none().mx(px(14.)).child(
            card(&t)
                .p(px(16.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(px(23.))
                        .line_height(px(32.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.line.clone()),
                )
                .child(
                    div()
                        .h(px(26.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .children(now.map(|r| {
                            let c = r.clone();
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    one(format!("= {r}"))
                                        .text_size(px(17.))
                                        .text_color(t.accent),
                                )
                                .child(round("copy", "copy", 26., false, &t).on_click(cx.listener(
                                    move |s, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(c.clone()));
                                        s.say("in the clipboard", "copy", cx)
                                    },
                                )))
                        })),
                ),
        );
        let quick = div()
            .flex_none()
            .px(px(14.))
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(
                [
                    ("to rub", " to rub"),
                    ("to usd", " to usd"),
                    ("to eur", " to eur"),
                    ("to km", " to km"),
                    ("to kg", " to kg"),
                    ("to cm", " to cm"),
                    ("to hex", " to hex"),
                ]
                .into_iter()
                .enumerate()
                .map(|(i, (n, x))| {
                    chip(("to", i), n, false, &t)
                        .on_click(cx.listener(move |s, _, w, cx| s.press(x, w, cx)))
                }),
            );
        let pad = div()
            .flex_none()
            .p(px(14.))
            .flex()
            .flex_col()
            .gap(px(7.))
            .children([0..5, 5..10, 10..15, 15..20, 20..24].map(|r| {
                div().flex().gap(px(7.)).children(r.map(|i| {
                    let k = KEYS[i];
                    let id = ElementId::Name(format!("key-{k}").into());
                    let n = key(&id);
                    let name = id.to_string();
                    let (digit, loud) =
                        (k.chars().all(|c| c.is_ascii_digit() || c == '.'), k == "=");
                    let base = if loud {
                        t.accent
                    } else if digit {
                        t.control
                    } else {
                        t.accent.alpha(0.13)
                    };
                    let s = squeeze(n);
                    lively(div().id(id).debug_selector(move || name), n)
                        .h(px(46.))
                        .when(loud, |d| d.flex_grow(2.).flex_basis(px(7.)))
                        .when(!loud, |d| d.flex_1())
                        .rounded(px(15.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .bg(mix(base, t.fg, 0.1 * warm(n)))
                        .text_size(px(18. * s.clamp(0.8, 1.12)))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if loud {
                            t.accent_fg
                        } else if digit {
                            t.fg
                        } else {
                            t.accent
                        })
                        .child(k)
                        .on_click(cx.listener(move |s, _, w, cx| s.press(k, w, cx)))
                }))
            }));
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(past)
            .child(show)
            .child(quick)
            .child(pad);
        let head = vec![
            space(),
            round("forget", "trash", 34., false, &t)
                .on_click(cx.listener(|s, _, _, cx| {
                    if !s.kept.past.is_empty() {
                        s.ask(
                            "forget all of it?",
                            "What was counted here goes away.",
                            "forget",
                            true,
                            |s, _, _| {
                                s.kept.past.clear();
                                store::write(&kept_file(), &s.kept)
                            },
                            cx,
                        )
                    }
                }))
                .into_any_element(),
        ];
        frame(self, Self::TITLE, head, body, window, &t, cx)
    }
}

#[cfg(test)]
impl Calc {
    pub fn state(&self, cx: &App) -> (String, Option<String>, usize) {
        (
            self.line.read(cx).text().into(),
            self.now.clone(),
            self.kept.past.len(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    #[test]
    fn as_people_write() {
        assert_eq!(plain("2,5×2"), "2.5*2");
        assert_eq!(plain("max(1,2)"), "max(1,2)");
        assert_eq!(plain("100 долларов в рубли"), "100 usd to rub");
        assert_eq!(plain("5км в мили"), "5 km to mile");
        assert_eq!(plain("$20"), "usd 20");
        assert_eq!(count("2,5*2").as_deref(), Some("5"));
        assert_eq!(count("15% от 200").as_deref(), Some("30"));
        assert!(count("5 км в метры").is_some() || count("5 km to m").as_deref() == Some("5000 m"));
    }
}
