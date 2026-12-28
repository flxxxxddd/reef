//! The colours and the way windows are drawn. From the strongest to the weakest:
//! `~/.config/reef/theme.json`, the palette a desktop shell makes from its wallpaper, and our own for light and dark
use gpui::{App, SharedString, WindowAppearance};
use gpui::{BoxShadow, Global, Hsla, Rgba, hsla, point, px};
use serde_json::Value;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::store::{config_home, state_home};

#[derive(Clone, Debug)]
pub struct Theme {
    pub dark: bool,
    pub glass: bool,
    pub radius: f32,
    pub speed: f32,
    /// nothing jumps over its place
    pub calm: bool,
    pub bg: Hsla,
    pub fg: Hsla,
    pub accent: Hsla,
    pub accent_fg: Hsla,
    pub muted: Hsla,
    pub danger: Hsla,
    /// surfaces: the window, a card on it, a control, a field, things above all
    pub panel: Hsla,
    pub card: Hsla,
    pub control: Hsla,
    pub field: Hsla,
    pub float: Hsla,
    pub line: Hsla,
    pub border: Hsla,
}

pub const HUES: [(&str, f32); 8] = [
    ("red", 6.),
    ("orange", 26.),
    ("yellow", 48.),
    ("green", 140.),
    ("teal", 176.),
    ("blue", 214.),
    ("purple", 270.),
    ("pink", 338.),
];

impl Global for Theme {}

static DARK: AtomicBool = AtomicBool::new(true);

/// what the desktop prefers; it counts when neither the user nor a shell says more
pub fn appearance(a: WindowAppearance) {
    DARK.store(
        matches!(a, WindowAppearance::Dark | WindowAppearance::VibrantDark),
        Relaxed,
    )
}

/// a window follows the desktop between light and dark
pub fn follow<V: 'static>(
    window: &mut gpui::Window,
    cx: &mut gpui::Context<V>,
) -> gpui::Subscription {
    cx.observe_window_appearance(window, |_, w, cx| {
        appearance(w.appearance());
        cx.set_global(Theme::load())
    })
}

static UI: OnceLock<SharedString> = OnceLock::new();
static MONO: OnceLock<SharedString> = OnceLock::new();
const UI_FONTS: [&str; 9] = [
    "Vela Sans",
    "Inter",
    "Adwaita Sans",
    "Cantarell",
    "Noto Sans",
    "Ubuntu",
    "Open Sans",
    "DejaVu Sans",
    "Liberation Sans",
];
const MONO_FONTS: [&str; 8] = [
    "JetBrainsMono Nerd Font",
    "JetBrains Mono",
    "Adwaita Mono",
    "Fira Code",
    "Noto Sans Mono",
    "Ubuntu Mono",
    "DejaVu Sans Mono",
    "Liberation Mono",
];

/// the first font of each list that is installed; `font` and `mono` in the theme file come before them
pub fn fonts(cx: &App) {
    let have = cx.text_system().all_font_names();
    let own = std::fs::read_to_string(config_home().join("reef/theme.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .unwrap_or(Value::Null);
    let first = |k: &str, l: &[&str]| {
        own[k]
            .as_str()
            .into_iter()
            .chain(l.iter().copied())
            .find(|n| have.iter().any(|h| h == n))
            .unwrap_or(l[0])
            .to_string()
    };
    UI.set(first("font", &UI_FONTS).into()).ok();
    MONO.set(first("mono", &MONO_FONTS).into()).ok();
}
pub fn ui_font() -> SharedString {
    UI.get().cloned().unwrap_or_else(|| UI_FONTS[0].into())
}
pub fn mono_font() -> SharedString {
    MONO.get().cloned().unwrap_or_else(|| MONO_FONTS[0].into())
}

fn hex(s: &str) -> Option<Hsla> {
    Rgba::try_from(s).ok().map(Hsla::from)
}

pub fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b) = (Rgba::from(a), Rgba::from(b));
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
    .into()
}

impl Theme {
    pub fn load() -> Theme {
        let json = |p: std::path::PathBuf| {
            std::fs::read_to_string(p)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .unwrap_or(Value::Null)
        };
        Theme::from(
            &json(config_home().join("reef/theme.json")),
            &json(state_home().join("rice/look.json")),
            &json(state_home().join("quickshell-shell.json")),
            DARK.load(Relaxed),
        )
    }

    /// `own`: the file of the user, `look` and `shell`: what a shell wrote for its programs. Each may be missing
    pub fn from(own: &Value, look: &Value, shell: &Value, system_dark: bool) -> Theme {
        let set = |n: &str| if own[n].is_null() { &shell[n] } else { &own[n] };
        let dark = own["mode"]
            .as_str()
            .or(look["mode"].as_str())
            .map_or(system_dark || look.is_object(), |m| m != "light");
        // a palette of the shell for the other mode does not fit
        let fits = look["mode"].as_str().is_none_or(|m| (m != "light") == dark);
        let c = |n: &str, by_dark: &str, by_light: &str| {
            own["colors"][n]
                .as_str()
                .and_then(hex)
                .or_else(|| look["colors"][n].as_str().filter(|_| fits).and_then(hex))
                .or_else(|| hex(if dark { by_dark } else { by_light }))
                .unwrap()
        };
        // glass wants a compositor that blurs what is behind: only a shell that says so gets it unasked
        let glass = set("glass").as_bool().unwrap_or(shell.is_object());
        let borders = set("borders").as_bool().unwrap_or(true);
        let (bg, bg_alt, fg, accent) = (
            c("bg", "#1b1115", "#fbf3ef"),
            c("bgAlt", "#2d1b20", "#f1e1da"),
            c("fg", "#f6dfd0", "#2b1a17"),
            c("accent", "#ef8f82", "#b4483a"),
        );
        let opacity = set("opacity")
            .as_f64()
            .unwrap_or(if shell.is_object() { 0.96 } else { 1. }) as f32;
        Theme {
            dark,
            glass,
            radius: set("radius").as_f64().unwrap_or(28.) as f32,
            speed: set("speed").as_f64().unwrap_or(1.) as f32,
            calm: false,
            bg,
            fg,
            accent,
            accent_fg: c("accentFg", "#241316", "#fff6f2"),
            muted: c("muted", "#c99b91", "#8a655c"),
            danger: c("danger", "#ff534d", "#c4231d"),
            panel: bg.alpha(if glass {
                if dark { 0.62 } else { 0.8 }
            } else {
                opacity
            }),
            card: if glass { fg.alpha(0.055) } else { bg_alt },
            control: if glass {
                fg.alpha(0.10)
            } else {
                mix(bg_alt, fg, 0.055)
            },
            field: if glass {
                bg.alpha(0.45)
            } else {
                mix(bg, bg_alt, 0.5)
            },
            float: mix(bg, fg, 0.035).alpha(if glass { 0.97 } else { 1. }),
            line: fg.alpha(0.07),
            border: if !borders {
                gpui::transparent_black()
            } else if glass {
                fg.alpha(0.16)
            } else {
                accent.alpha(0.4)
            },
        }
    }

    /// a colour of a kind of files, as loud as the accent
    pub fn hue(&self, deg: f32) -> Hsla {
        let s = self.accent.s.clamp(0.42, 0.72);
        hsla(deg / 360., s, if self.dark { 0.74 } else { 0.40 }, 1.)
    }

    pub fn shadow(&self) -> Vec<BoxShadow> {
        let k = if self.dark { 0.45 } else { 0.18 };
        vec![
            BoxShadow {
                color: hsla(0., 0., 0., k),
                offset: point(px(0.), px(14.)),
                blur_radius: px(38.),
                spread_radius: px(-6.),
                inset: false,
            },
            BoxShadow {
                color: hsla(0., 0., 0., k * 0.5),
                offset: point(px(0.), px(2.)),
                blur_radius: px(8.),
                spread_radius: px(0.),
                inset: false,
            },
        ]
    }

    pub fn ms(&self, n: u64) -> std::time::Duration {
        std::time::Duration::from_micros(((n as f32 * self.speed * 1000.) as u64).max(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn who_says_what_it_looks_like() {
        let no = Value::Null;
        // nobody says anything: our own colours, the mode of the desktop, and a window that is not seen through
        let (d, l) = (
            Theme::from(&no, &no, &no, true),
            Theme::from(&no, &no, &no, false),
        );
        assert!(d.dark && !l.dark && !d.glass && d.panel.a == 1. && d.bg.l < 0.2 && l.bg.l > 0.9);
        // a shell: its palette, its mode, glass unless it says no
        let look = json!({ "mode": "light", "colors": { "accent": "#0000ff" } });
        let t = Theme::from(&no, &look, &json!({ "radius": 9 }), true);
        assert!(!t.dark && t.glass && t.radius == 9. && (t.accent.h * 360. - 240.).abs() < 1.);
        assert!(!Theme::from(&no, &look, &json!({ "glass": false }), true).glass);
        // the user is stronger than both
        let t = Theme::from(
            &json!({ "mode": "dark", "glass": false, "colors": { "bg": "#000000" } }),
            &look,
            &json!({}),
            false,
        );
        assert!(t.dark && !t.glass && t.bg.l == 0. && t.accent.h * 360. < 30.);
    }
}
