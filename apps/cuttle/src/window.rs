//! the window: the colour of now, what was before it, and what can be done with it
use std::cell::Cell;
use std::rc::Rc;

use coral::input::{Input, InputEvent};
use coral::menu::MenuItem;
use coral::win::*;
use coral::{app, desktop};
use gpui::*;

use crate::colour::{Colour, FORMS, Form, MODELS, read};
use crate::kept::{Kept, Palette, Settings};
use crate::picker::{self, Took};

pub fn paint(c: Colour) -> Hsla {
    let [r, g, b] = c.0.map(|x| x as f32);
    Rgba { r, g, b, a: 1. }.into()
}

pub struct Cuttle {
    pub core: Core<Cuttle>,
    pub kept: Kept,
    pub set: Settings,
    pub now: Colour,
    /// where the sliders stand: a grey has no hue, but the slider keeps the one it had
    pub parts: [f64; 3],
    pub line: Entity<Input>,
    /// what is typed is not a colour yet
    pub odd: bool,
    pub name: Entity<Input>,
    pub naming: Option<usize>,
    pub held: Option<usize>,
    pub rails: [Rc<Cell<Bounds<Pixels>>>; 3],
    /// how far back in the past
    at: Option<usize>,
    picking: bool,
    _subs: Vec<Subscription>,
}

impl Win for Cuttle {
    const TITLE: &'static str = "cuttle";
    const ICON: &'static str = "color-picker";
    fn core(&mut self) -> &mut Core<Self> {
        &mut self.core
    }
    fn may_close(&mut self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.save();
        true
    }
    fn key(
        &mut self,
        k: &str,
        m: Modifiers,
        typing: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if m.control && k == "l" {
            self.type_it(w, cx);
            return true;
        }
        if typing || m.alt || m.platform {
            return false;
        }
        match k {
            "v" if m.control => self.paste(cx),
            "c" => self.copy(self.set.form, cx),
            _ if m.control => return false,
            "space" | "p" => self.pick(cx),
            "/" => self.type_it(w, cx),
            "k" => self.keep(None, cx),
            "x" => self.swap(cx),
            "left" => self.back(1, cx),
            "right" => self.back(-1, cx),
            "tab" => {
                let n = if m.shift { 2 } else { 1 };
                self.turn_to((self.kept.page + n) % 3, cx)
            }
            k => {
                // as the keys lie: the tenth is 0
                let Some(n) = k.parse::<usize>().ok().filter(|n| *n < 10) else {
                    return false;
                };
                self.copy(FORMS[(n + 9) % 10].0, cx)
            }
        }
        true
    }
}

impl Cuttle {
    /// `took`: colours that were just chosen, the last of them is shown
    pub fn new(took: Vec<Colour>, window: &mut Window, cx: &mut Context<Self>) -> Cuttle {
        let line = cx.new(|cx| Input::new("", "#ff7f50, hsl(16, 100%, 66%), coral", window, cx));
        let name = cx.new(|cx| Input::new("", "a new palette", window, cx));
        let subs = vec![
            cx.subscribe_in(&line, window, |s, _, e, w, cx| match e {
                InputEvent::Changed => s.typed(cx),
                InputEvent::Submit => {
                    if s.odd {
                        s.wrong("this is not a colour", cx)
                    } else {
                        s.kept.remember(s.now);
                        s.leave_field(w, cx)
                    }
                }
                InputEvent::Cancel => s.leave_field(w, cx),
                InputEvent::Blur => {
                    s.odd = false;
                    s.show(cx)
                }
                _ => {}
            }),
            cx.subscribe_in(&name, window, |s, _, e, w, cx| match e {
                InputEvent::Submit => s.named(w, cx),
                InputEvent::Cancel => {
                    s.naming = None;
                    s.name.update(cx, |i, cx| i.set("", cx));
                    s.leave_field(w, cx)
                }
                _ => {}
            }),
        ];
        let kept = Kept::load();
        let now = kept.pair[kept.slot];
        let mut s = Cuttle {
            core: Core::new(window, cx),
            parts: kept.model.of(now),
            kept,
            set: Settings::load(),
            now,
            line,
            odd: false,
            name,
            naming: None,
            held: None,
            rails: Default::default(),
            at: None,
            picking: false,
            _subs: subs,
        };
        for c in &took {
            s.kept.remember(*c)
        }
        s.set_to(took.last().copied().unwrap_or(now), cx);
        if !took.is_empty() {
            s.save()
        }
        s
    }

    /// later starts have only their words here, the window is this one
    pub fn listen(&mut self, cx: &mut Context<Self>) {
        let rx = app::listen("cuttle");
        cx.spawn(async move |this, cx| {
            while let Ok(a) = rx.recv().await {
                if this.update(cx, |s, cx| s.told(&a, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn told(&mut self, a: &[String], cx: &mut Context<Self>) {
        match a.first().map(String::as_str) {
            Some("--pick") => return self.pick_then(true, cx),
            Some("--took") => {
                if let Some(c) = a.get(1).and_then(|c| read(c)) {
                    self.kept.remember(c);
                    self.save();
                    cx.notify()
                }
                return;
            }
            Some(_) => {
                if let Some(c) = read(&a.join(" ")) {
                    self.chosen(c, cx)
                }
            }
            None => {}
        }
        later(cx, || desktop::front("cuttle"), |_, _, _| {})
    }

    pub fn save(&mut self) {
        self.kept.pair[self.kept.slot] = self.now.whole();
        self.kept.save()
    }

    /// another colour is the one of now
    pub fn set_to(&mut self, c: Colour, cx: &mut Context<Self>) {
        self.now = c;
        let old = self.parts;
        self.parts = self.kept.model.of(c);
        for (i, p) in self.kept.model.parts().iter().enumerate() {
            let grey = c.oklch()[1] < 1e-4;
            if p.0 == "hue" && grey {
                self.parts[i] = old[i]
            }
        }
        self.show(cx);
        cx.notify()
    }

    /// the line says what the colour is, unless somebody types there
    fn show(&mut self, cx: &mut Context<Self>) {
        let t = self.now.write(self.set.form);
        self.line.update(cx, |i, cx| i.set(&t, cx))
    }

    /// chosen, not just passed on the way
    pub fn chosen(&mut self, c: Colour, cx: &mut Context<Self>) {
        self.at = None;
        self.kept.remember(c);
        self.set_to(c, cx);
        self.save()
    }

    /// one from the past, a palette or a family: the past stays in its order
    pub fn look_at(&mut self, c: Colour, cx: &mut Context<Self>) {
        self.at = self.kept.past.iter().position(|p| *p == c);
        self.set_to(c, cx);
        self.save()
    }

    fn back(&mut self, by: isize, cx: &mut Context<Self>) {
        let n = self.kept.past.len();
        if n == 0 {
            return;
        }
        let to = match self.at {
            Some(i) => i.saturating_add_signed(by).min(n - 1),
            // the first may be the one that is seen already
            None if self.kept.past[0] == self.now.whole() => usize::from(by > 0 && n > 1),
            None => 0,
        };
        self.look_at(self.kept.past[to], cx);
        self.at = Some(to)
    }

    pub fn turn_to(&mut self, page: usize, cx: &mut Context<Self>) {
        self.kept.page = page;
        self.save();
        cx.notify()
    }

    // --- typing

    fn type_it(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let f = self.line.read(cx).focus.clone();
        w.focus(&f, cx);
        self.line.update(cx, |i, cx| {
            let n = i.text().len();
            i.select(0..n, cx)
        })
    }
    fn leave_field(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.odd = false;
        self.show(cx);
        self.save();
        let f = self.core.focus.clone();
        w.focus(&f, cx);
        cx.notify()
    }
    fn typed(&mut self, cx: &mut Context<Self>) {
        let c = read(self.line.read(cx).text());
        self.odd = c.is_none();
        if let Some(c) = c {
            // the line itself is left alone
            self.now = c;
            self.parts = self.kept.model.of(c)
        }
        cx.notify()
    }
    fn paste(&mut self, cx: &mut Context<Self>) {
        match cx
            .read_from_clipboard()
            .and_then(|i| i.text())
            .and_then(|t| read(&t))
        {
            Some(c) => self.chosen(c, cx),
            None => self.wrong("there is no colour in the clipboard", cx),
        }
    }

    // --- sliders

    pub fn model(&mut self, n: usize, cx: &mut Context<Self>) {
        self.kept.model = MODELS[n].0;
        self.set_to(self.now, cx);
        self.save()
    }
    pub fn slide(&mut self, i: usize, to: f64, cx: &mut Context<Self>) {
        self.parts[i] = to.clamp(0., self.kept.model.parts()[i].1);
        self.now = self.kept.model.colour(self.parts);
        self.at = None;
        self.show(cx);
        cx.notify()
    }
    pub fn drag(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(i) = self.held else { return };
        let b = self.rails[i].get();
        let (x0, wide) = (f32::from(b.origin.x) + 10., f32::from(b.size.width) - 20.);
        if wide > 1. {
            let p = ((f32::from(x) - x0) / wide).clamp(0., 1.) as f64;
            self.slide(i, p * self.kept.model.parts()[i].1, cx)
        }
    }
    pub fn drop_it(&mut self, cx: &mut Context<Self>) {
        if self.held.take().is_some() {
            self.save();
            cx.notify()
        }
    }

    // --- the screen

    pub fn pick(&mut self, cx: &mut Context<Self>) {
        self.pick_then(false, cx)
    }
    /// `front`: the window was asked from somewhere else, so it shows itself afterwards
    fn pick_then(&mut self, front: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.picking, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let me = this.clone();
            let r = picker::pick(cx, move |t, cx| {
                me.update(cx, |s, cx| s.took(t, cx)).ok();
            })
            .await;
            if front && matches!(r, Ok(true)) {
                coral::off(|| desktop::front("cuttle")).await
            }
            this.update(cx, |s, cx| {
                s.picking = false;
                if let Err(e) = r {
                    s.wrong(e, cx)
                }
                cx.notify()
            })
            .ok();
        })
        .detach();
    }
    pub fn took(&mut self, t: Took, cx: &mut Context<Self>) {
        self.chosen(t.colour, cx)
    }

    // --- what is done with it

    pub fn copy(&mut self, f: Form, cx: &mut Context<Self>) {
        let t = self.now.write(f);
        self.kept.remember(self.now);
        self.save();
        self.put(t.clone(), &t, cx)
    }
    /// into the clipboard; `what` is told
    pub fn put(&mut self, t: String, what: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(t));
        self.say(format!("{what} is in the clipboard"), "copy", cx)
    }
    pub fn first(&mut self, f: Form, cx: &mut Context<Self>) {
        self.set.form = f;
        self.set.save();
        self.show(cx);
        cx.notify()
    }
    pub fn keep(&mut self, into: Option<usize>, cx: &mut Context<Self>) {
        let (n, new) = self.kept.keep(self.now, into);
        self.save();
        if new {
            self.say(format!("kept in {n}"), "heart", cx)
        } else {
            self.say(format!("{n} has it already"), "heart", cx)
        }
    }
    pub fn swap(&mut self, cx: &mut Context<Self>) {
        self.kept.pair[self.kept.slot] = self.now.whole();
        self.kept.pair.swap(0, 1);
        self.set_to(self.kept.pair[self.kept.slot], cx);
        self.save()
    }
    /// the text or what is behind it is the colour of now
    pub fn slot(&mut self, n: usize, cx: &mut Context<Self>) {
        self.save();
        self.kept.slot = n;
        self.at = None;
        self.set_to(self.kept.pair[n], cx);
        self.save()
    }

    // --- palettes

    fn named(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let n = self.name.read(cx).text().trim().to_string();
        if n.is_empty() {
            return;
        }
        match self.naming.take() {
            Some(i) => self.kept.palettes[i].name = n,
            None => {
                self.kept.palettes.push(Palette {
                    name: n,
                    colours: vec![],
                });
                self.kept.into = self.kept.palettes.len() - 1
            }
        }
        self.name.update(cx, |i, cx| i.set("", cx));
        self.leave_field(w, cx)
    }
    pub fn family(&mut self, name: &str, v: Vec<Colour>, cx: &mut Context<Self>) {
        let mut colours: Vec<Colour> = vec![];
        for c in v {
            if !colours.contains(&c) {
                colours.push(c)
            }
        }
        self.kept.palettes.push(Palette {
            name: format!("{} of {}", name, self.now.name().0),
            colours,
        });
        self.kept.into = self.kept.palettes.len() - 1;
        self.save();
        self.say("kept as a palette", "heart", cx)
    }

    pub fn palette_menu(&self, n: usize) -> Vec<MenuItem<Self>> {
        let copied = |title: &'static str, icon, f: fn(&Palette, Form) -> String| {
            MenuItem::act(title, icon, "", move |s: &mut Self, _, cx| {
                let t = f(&s.kept.palettes[n], s.set.form);
                s.put(t, "the palette", cx)
            })
        };
        vec![
            MenuItem::act("rename", "pencil", "", move |s: &mut Self, w, cx| {
                let t = s.kept.palettes[n].name.clone();
                s.naming = Some(n);
                s.name.update(cx, |i, cx| {
                    i.set(&t, cx);
                    i.select(0..t.len(), cx)
                });
                let f = s.name.read(cx).focus.clone();
                w.focus(&f, cx)
            }),
            MenuItem::Line,
            copied("copy as a list", "list", Palette::list),
            copied("copy for css", "braces", Palette::css),
            copied("copy for gimp", "palette", |p, _| p.gpl()),
            MenuItem::Line,
            MenuItem::act("remove", "trash", "", move |s: &mut Self, _, cx| {
                let p = &s.kept.palettes[n];
                let (name, many) = (p.name.clone(), p.colours.len());
                s.ask(
                    &format!("remove “{name}”?"),
                    &format!("{} in it go away.", coral::model::plural(many, "colour")),
                    "remove",
                    true,
                    move |s, _, _| {
                        s.kept.remove(n);
                        s.naming = None;
                        s.save()
                    },
                    cx,
                )
            }),
        ]
    }

    /// for a colour that is somewhere; `from`: the palette it is in, none for the past
    pub fn colour_menu(&self, c: Colour, from: Option<usize>) -> Vec<MenuItem<Self>> {
        let f = self.set.form;
        let mut v = vec![MenuItem::act(
            "copy",
            "copy",
            "",
            move |s: &mut Self, _, cx| {
                let t = c.write(f);
                s.put(t.clone(), &t, cx)
            },
        )];
        let into: Vec<_> = self
            .kept
            .palettes
            .iter()
            .enumerate()
            .filter(|p| Some(p.0) != from)
            .map(|(i, p)| {
                MenuItem::act(p.name.clone(), "palette", "", move |s: &mut Self, _, cx| {
                    let (n, _) = s.kept.keep(c, Some(i));
                    s.save();
                    s.say(format!("kept in {n}"), "heart", cx)
                })
            })
            .collect();
        if !into.is_empty() {
            v.push(MenuItem::More {
                title: "keep in".into(),
                icon: "heart",
                items: into,
            })
        }
        v.push(MenuItem::Line);
        v.push(MenuItem::act(
            if from.is_some() { "take out" } else { "forget" },
            "x",
            "",
            move |s: &mut Self, _, cx| {
                match from {
                    Some(n) => s.kept.palettes[n].colours.retain(|x| *x != c),
                    None => s.kept.past.retain(|x| *x != c),
                }
                s.at = None;
                s.save();
                cx.notify()
            },
        ));
        v
    }
    pub fn forget(&mut self, cx: &mut Context<Self>) {
        self.ask(
            "forget the past?",
            "The colours of late go away, the palettes stay.",
            "forget",
            true,
            |s, _, _| {
                s.kept.past.clear();
                s.at = None;
                s.save()
            },
            cx,
        )
    }
}
