//! what stays between two starts: the colours of late, the palettes, and what the window looked like
use std::path::PathBuf;

use coral::{app, store};
use serde::{Deserialize, Serialize};

use crate::colour::{Colour, Form, Model};

const PAST: usize = 64;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Palette {
    pub name: String,
    pub colours: Vec<Colour>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// the newest first
    pub past: Vec<Colour>,
    pub palettes: Vec<Palette>,
    /// the palette that gets what is kept
    pub into: usize,
    /// a text and what is behind it; one of them is the colour of the window
    pub pair: [Colour; 2],
    pub slot: usize,
    pub model: Model,
    pub page: usize,
}

impl Default for Kept {
    fn default() -> Kept {
        Kept {
            past: vec![],
            palettes: vec![],
            into: 0,
            pair: [[255, 127, 80].into(), [20, 24, 38].into()],
            slot: 0,
            model: Model::default(),
            page: 0,
        }
    }
}

/// what somebody chose
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// how a colour is copied when nothing else is said
    pub form: Form,
}

fn file() -> PathBuf {
    store::state_dir("cuttle").join("colours.json")
}
fn settings_file() -> PathBuf {
    store::config_dir("cuttle").join("settings.json")
}

impl Settings {
    pub fn load() -> Settings {
        store::read(&settings_file())
    }
    pub fn save(&self) {
        store::write(&settings_file(), self)
    }
}

impl Kept {
    pub fn load() -> Kept {
        let mut k: Kept = store::read(&file());
        k.slot = k.slot.min(1);
        k.page = k.page.min(2);
        k.into = k.into.min(k.palettes.len().saturating_sub(1));
        k
    }
    pub fn save(&self) {
        store::write(&file(), self)
    }

    /// to the front of the past; the same one is there only once
    pub fn remember(&mut self, c: Colour) {
        let c = c.whole();
        self.past.retain(|p| *p != c);
        self.past.insert(0, c);
        self.past.truncate(PAST);
    }

    /// into the palette for it, which is made when there is none. Its name, and whether the colour is new there
    pub fn keep(&mut self, c: Colour, into: Option<usize>) -> (String, bool) {
        if self.palettes.is_empty() {
            self.palettes.push(Palette {
                name: "my colours".into(),
                colours: vec![],
            })
        }
        let n = into.unwrap_or(self.into).min(self.palettes.len() - 1);
        self.into = n;
        let (p, c) = (&mut self.palettes[n], c.whole());
        let new = !p.colours.contains(&c);
        if new {
            p.colours.push(c)
        }
        (p.name.clone(), new)
    }

    pub fn remove(&mut self, n: usize) {
        self.palettes.remove(n);
        if self.into > n || self.into == self.palettes.len() {
            self.into = self.into.saturating_sub(1)
        }
    }
}

/// a colour that was taken without a window: the window that is open learns of it, else the file does
pub fn remember(c: Colour) {
    if !app::elsewhere("cuttle", &["--took".into(), c.hex()]) {
        let mut k = Kept::load();
        k.remember(c);
        k.save()
    }
}

impl Palette {
    pub fn list(&self, f: Form) -> String {
        self.colours
            .iter()
            .map(|c| c.write(f))
            .collect::<Vec<_>>()
            .join("\n")
    }
    /// custom properties of CSS
    pub fn css(&self, f: Form) -> String {
        let name: String = self
            .name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '-' })
            .collect();
        let name = match name.trim_matches('-') {
            "" => "colour",
            n => n,
        };
        let v: String = self
            .colours
            .iter()
            .enumerate()
            .map(|(i, c)| format!("  --{name}-{}: {};\n", i + 1, c.write(f)))
            .collect();
        format!(":root {{\n{v}}}\n")
    }
    /// for GIMP, Inkscape and Krita
    pub fn gpl(&self) -> String {
        let v: String = self
            .colours
            .iter()
            .map(|c| {
                let [r, g, b] = c.bytes();
                format!("{r:3} {g:3} {b:3}\t{}\n", c.name().0)
            })
            .collect();
        let name = self.name.replace(['\n', '\r'], " ");
        format!("GIMP Palette\nName: {name}\nColumns: 0\n#\n{v}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colour::read;

    fn c(t: &str) -> Colour {
        read(t).unwrap()
    }

    #[test]
    fn the_past() {
        let mut k = Kept::default();
        for t in ["red", "blue", "red"] {
            k.remember(c(t))
        }
        assert_eq!(k.past, [c("red"), c("blue")]);
        for i in 0..100 {
            k.remember([i, 0, 0].into())
        }
        assert_eq!((k.past.len(), k.past[0]), (PAST, [99, 0, 0].into()));
    }

    #[test]
    fn palettes() {
        let mut k = Kept::default();
        assert_eq!(k.keep(c("red"), None), ("my colours".into(), true));
        assert!(!k.keep(c("red"), None).1);
        k.palettes.push(Palette {
            name: "The Sea!".into(),
            colours: vec![],
        });
        k.keep(c("teal"), Some(1));
        k.keep(c("navy"), None);
        assert_eq!(k.palettes[1].colours, [c("teal"), c("navy")]);
        assert_eq!(
            k.palettes[1].css(Form::Hex),
            ":root {\n  --the-sea-1: #008080;\n  --the-sea-2: #000080;\n}\n"
        );
        assert_eq!(
            k.palettes[1].gpl(),
            "GIMP Palette\nName: The Sea!\nColumns: 0\n#\n  0 128 128\tteal\n  0   0 128\tnavy\n"
        );
        assert_eq!(
            k.palettes[1].list(Form::Rgb),
            "rgb(0, 128, 128)\nrgb(0, 0, 128)"
        );
        k.remove(0);
        assert_eq!((k.into, k.palettes.len()), (0, 1));
        k.remove(0);
        assert_eq!((k.into, k.palettes.len()), (0, 0));
    }

    #[test]
    fn it_comes_back() {
        let _one = crate::walk::turn();
        assert_eq!(Kept::load(), Kept::default());
        let mut k = Kept::default();
        k.keep(c("teal"), None);
        k.model = Model::Oklch;
        k.save();
        assert_eq!(Kept::load(), k);
        // nobody runs: it goes straight into the file
        // SAFETY: only this test looks for a running window
        unsafe { std::env::remove_var("XDG_RUNTIME_DIR") };
        remember(c("navy"));
        assert_eq!(Kept::load().past, [c("navy")]);
        // from a newer version, or by hand
        std::fs::write(file(), r#"{"slot": 7, "page": 9, "into": 5, "more": 1}"#).unwrap();
        let k = Kept::load();
        assert_eq!((k.slot, k.page, k.into), (1, 2, 0))
    }
}
