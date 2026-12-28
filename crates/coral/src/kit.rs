//! pieces that everything here is drawn with
use std::borrow::Cow;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::*;
use include_dir::{Dir, include_dir};

use crate::model::{Entry, Kind};
use crate::motion;
use crate::theme::{Theme, mix};

static ICONS: Dir = include_dir!("$CARGO_MANIFEST_DIR/icons");

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, p: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS.get_file(p).map(|f| Cow::Borrowed(f.contents())))
    }
    fn list(&self, _: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(ICONS
            .files()
            .map(|f| f.path().to_string_lossy().into_owned().into())
            .collect())
    }
}

pub fn icon(n: &str, size: f32, c: impl Into<Hsla>) -> Svg {
    svg()
        .path(format!("{n}.svg"))
        .size(px(size))
        .flex_none()
        .text_color(c)
}

/// the same, turned and stretched
pub fn icon_as(n: &str, size: f32, c: impl Into<Hsla>, scale: f32, degrees: f32) -> Svg {
    let mut m = Transformation::scale(gpui::size(scale, scale));
    if degrees != 0. {
        m = m.with_rotation(radians(degrees.to_radians()))
    }
    icon(n, size, c).with_transformation(m)
}

/// knows about the pointer over it and the finger on it. The press ends here: what is below (the bar that moves the window) must not take it
pub fn lively(d: Stateful<Div>, k: u64) -> Stateful<Div> {
    warmed(d, k)
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            motion::press(k, true);
            w.refresh()
        })
        .on_mouse_up(MouseButton::Left, move |_, w, _| {
            motion::press(k, false);
            w.refresh()
        })
        .on_mouse_up_out(MouseButton::Left, move |_, w, _| {
            motion::press(k, false);
            w.refresh()
        })
}

/// only the pointer
pub fn warmed(d: Stateful<Div>, k: u64) -> Stateful<Div> {
    d.on_hover(move |h, w, _| {
        motion::hot(k, *h);
        w.refresh()
    })
}

pub fn faint(c: Hsla, k: f32) -> Hsla {
    c.alpha(c.a * k.clamp(0., 1.))
}

/// a round quiet button
pub fn round(id: impl Into<ElementId>, n: &str, size: f32, on: bool, t: &Theme) -> Stateful<Div> {
    round_in(id, n, size, on, true, t)
}

/// `fill`: whether it shows itself that it is on
pub fn round_in(
    id: impl Into<ElementId>,
    n: &str,
    size: f32,
    on: bool,
    fill: bool,
    t: &Theme,
) -> Stateful<Div> {
    let id = id.into();
    let k = motion::key(&id);
    let lit = motion::turn(motion::key((k, "on")), on, 180., 0.);
    let bg = mix(
        faint(t.control, motion::warm(k)),
        t.accent.alpha(0.2),
        if fill { lit } else { 0. },
    );
    let name = id.to_string();
    lively(
        div()
            .id(id)
            .debug_selector(move || name)
            .flex_none()
            .size(px(size))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .bg(bg),
        k,
    )
    .child(icon_as(
        n,
        size * 0.53,
        mix(t.muted, t.accent, lit),
        motion::squeeze(k),
        0.,
    ))
}

pub fn button(
    id: impl Into<ElementId>,
    label: &str,
    loud: bool,
    danger: bool,
    t: &Theme,
) -> Stateful<Div> {
    let id = id.into();
    let k = motion::key(&id);
    let (bg, fg) = if danger {
        (t.danger, t.bg)
    } else if loud {
        (t.accent, t.accent_fg)
    } else {
        (t.control, t.fg)
    };
    let over = if loud || danger {
        mix(bg, t.fg, 0.12)
    } else {
        t.fg.alpha(0.16)
    };
    // it can't be scaled whole, so it sinks
    let s = motion::squeeze(k);
    let name = id.to_string();
    lively(
        div()
            .id(id)
            .debug_selector(move || name)
            .flex_none()
            .h(px(34.))
            .px(px(16.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(7.))
            .bg(mix(bg, over, motion::warm(k)))
            .text_color(fg)
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .relative()
            .top(px((1. - s.min(1.)) * 12.)),
        k,
    )
    .child(label.to_string())
}

pub fn chip(id: impl Into<ElementId>, label: &str, on: bool, t: &Theme) -> Stateful<Div> {
    let id = id.into();
    let k = motion::key(&id);
    let lit = motion::turn(motion::key((k, "on")), on, 180., 0.);
    let s = motion::squeeze(k);
    let name = id.to_string();
    lively(
        div()
            .id(id)
            .debug_selector(move || name)
            .flex_none()
            .h(px(27.))
            .px(px(11.))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(px(12.))
            .cursor_pointer()
            .relative()
            .top(px((1. - s.min(1.)) * 10.))
            .bg(mix(
                mix(t.control, t.fg.alpha(0.16), motion::warm(k)),
                t.accent,
                lit,
            ))
            .text_color(mix(t.fg, t.accent_fg, lit))
            .when(on, |d| d.font_weight(FontWeight::SEMIBOLD)),
        k,
    )
    .child(label.to_string())
}

pub fn switch(id: impl Into<ElementId>, on: bool, t: &Theme) -> Stateful<Div> {
    let id = id.into();
    let k = motion::key(&id);
    let (lit, x) = (
        motion::turn(motion::key((k, "on")), on, 150., 0.),
        motion::turn(motion::key((k, "x")), on, 320., 1.6),
    );
    lively(
        div()
            .id(id)
            .flex_none()
            .w(px(42.))
            .h(px(24.))
            .rounded_full()
            .relative()
            .cursor_pointer()
            .bg(mix(t.control, t.accent, lit)),
        k,
    )
    .child(
        div()
            .absolute()
            .top(px(3.))
            .left(px(3. + 18. * x))
            .size(px(18.))
            .rounded_full()
            .bg(mix(t.muted, t.accent_fg, lit)),
    )
}

pub fn field(t: &Theme) -> Div {
    div()
        .h(px(36.))
        .px(px(13.))
        .rounded(px(13.))
        .bg(t.field)
        .border_1()
        .border_color(t.line)
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(13.))
        .text_color(t.fg)
}

pub fn keycap(k: &str, t: &Theme) -> Div {
    div()
        .flex_none()
        .px(px(6.))
        .h(px(19.))
        .rounded(px(6.))
        .bg(t.control)
        .text_color(t.muted)
        .text_size(px(10.5))
        .flex()
        .items_center()
        .child(k.to_string())
}

pub fn label(s: &str, t: &Theme) -> Div {
    div()
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.muted.alpha(0.75))
        .child(s.to_string())
}

/// one line that ends with dots
pub fn one(s: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(s.into())
}

/// the sign on folders that everybody knows
pub fn folder_sign(e: &Entry) -> Option<&'static str> {
    use crate::store::user_dir;
    use std::sync::OnceLock;
    static K: OnceLock<Vec<(std::path::PathBuf, &str)>> = OnceLock::new();
    let k = K.get_or_init(|| {
        [
            ("DESKTOP", "device-desktop"),
            ("DOWNLOAD", "download"),
            ("DOCUMENTS", "file-text"),
            ("PICTURES", "photo"),
            ("MUSIC", "music"),
            ("VIDEOS", "movie"),
            ("PROJECTS", "code"),
            ("TEMPLATES", "copy"),
            ("PUBLICSHARE", "share"),
        ]
        .iter()
        .filter_map(|(n, i)| user_dir(n).map(|d| (d, *i)))
        .collect()
    });
    if let Some((_, i)) = k
        .iter()
        .find(|(d, _)| d == &e.path && d != &crate::model::home())
    {
        return Some(i);
    }
    Some(match e.name.to_lowercase().as_str() {
        ".git" | ".github" | "git" => "brand-git",
        "src" | "code" | "dev" | "projects" | "repos" => "code",
        "node_modules" | "vendor" | "target" | "build" | "dist" => "package",
        ".config" | "config" | "settings" | "etc" => "settings",
        "screenshots" | "photos" | "images" | "pictures" | "img" => "photo",
        "wallpapers" => "wallpaper",
        "books" | "library" => "book",
        "music" | "audio" | "sounds" => "music",
        "videos" | "movies" | "recordings" => "movie",
        "fonts" => "letter-case",
        "games" | "steam" => "apps",
        "backup" | "backups" => "history",
        "docs" | "documents" | "notes" => "file-text",
        "bin" | "scripts" => "terminal-2",
        "downloads" => "download",
        ".ssh" | ".gnupg" | "keys" => "key",
        _ => return None,
    })
}

/// the picture of a file: its own look when there is one, else a page or a folder in the colours of the wallpaper
pub fn picture(e: &Entry, size: f32, thumb: Option<Arc<RenderImage>>, t: &Theme) -> Div {
    let d = div()
        .relative()
        .flex_none()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center();
    let layer = |n: &str, c: Hsla| {
        svg()
            .absolute()
            .top_0()
            .left_0()
            .path(format!("{n}.svg"))
            .size(px(size))
            .text_color(c)
    };
    let d = if e.dir {
        let base = motion::tint(&e.path).map(|h| t.hue(h)).unwrap_or(t.accent);
        let (back, front) = if t.dark {
            (mix(base, t.bg, 0.42), mix(base, t.bg, 0.12))
        } else {
            (mix(base, t.bg, 0.30), mix(base, t.bg, 0.52))
        };
        let ink = if t.dark {
            mix(base, t.bg, 0.72)
        } else {
            mix(base, t.fg, 0.1)
        };
        d.child(layer("shape-folder-back", back))
            .child(layer("shape-folder-front", front))
            .child(layer(
                "shape-folder-shine",
                white().alpha(if t.dark { 0.55 } else { 0.8 }),
            ))
            .when_some(folder_sign(e).filter(|_| size >= 26.), |d, n| {
                d.child(
                    div()
                        .absolute()
                        .top(px(size * 0.40))
                        .left(px(size * 0.335))
                        .child(icon(n, size * 0.33, ink.alpha(0.8))),
                )
            })
    } else if let Some(i) = thumb {
        let s = i.size(0);
        let k = (size / s.width.0 as f32).min(size / s.height.0 as f32);
        let (w, h) = (s.width.0 as f32 * k, s.height.0 as f32 * k);
        let clear = matches!(e.kind, Kind::Vector | Kind::Font);
        d.child(
            div()
                .w(px(w))
                .h(px(h))
                .rounded(px((size * 0.09).clamp(3., 12.)))
                .overflow_hidden()
                .relative()
                .when(!clear, |d| {
                    d.shadow(vec![BoxShadow {
                        color: black().alpha(0.22),
                        offset: point(px(0.), px(size * 0.02)),
                        blur_radius: px(size * 0.07),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                })
                .child(img(i).size_full().rounded(px((size * 0.09).clamp(3., 12.))))
                .when(e.kind == Kind::Video && size >= 40., |d| {
                    d.child(
                        div()
                            .absolute()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .size(px(size * 0.32))
                                    .rounded_full()
                                    .bg(black().alpha(0.5))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon("player-play", size * 0.17, white())),
                            ),
                    )
                }),
        )
    } else {
        let hue = e.kind.hue().map(|h| t.hue(h)).unwrap_or(t.muted);
        let (body, fold) = if t.dark {
            (mix(t.bg, hue, 0.26), mix(t.bg, hue, 0.62))
        } else {
            (mix(t.bg, hue, 0.17), mix(t.bg, hue, 0.5))
        };
        d.child(layer("shape-file", body))
            .child(layer("shape-file-fold", fold))
            .child(
                div()
                    .absolute()
                    .top(px(size * 0.40))
                    .left(px(size * 0.32))
                    .child(icon(
                        e.kind.icon(),
                        size * 0.36,
                        if t.dark { mix(hue, white(), 0.12) } else { hue },
                    )),
            )
    };
    d.when(e.link.is_some(), |d| {
        d.child(
            div()
                .absolute()
                .bottom(px(size * 0.04))
                .left(px(size * 0.04))
                .size(px((size * 0.27).max(9.)))
                .rounded_full()
                .bg(t.bg)
                .flex()
                .items_center()
                .justify_center()
                .child(icon(
                    if e.broken { "link-off" } else { "link" },
                    (size * 0.17).max(7.),
                    if e.broken { t.danger } else { t.fg },
                )),
        )
    })
}

pub fn tag_dots(tags: &[String], all: &[(String, f32)], t: &Theme) -> Div {
    div().flex_none().flex().gap(px(3.)).children(
        tags.iter()
            .take(4)
            .map(|n| div().size(px(8.)).rounded_full().bg(tag_color(n, all, t))),
    )
}

pub fn tag_color(n: &str, all: &[(String, f32)], t: &Theme) -> Hsla {
    all.iter()
        .find(|a| a.0 == n)
        .map(|a| t.hue(a.1))
        .unwrap_or(t.muted)
}

/// things that come on top of all: they rise a little and appear
pub fn rise(id: impl Into<ElementId>, d: Div, ms: u64, t: &Theme) -> AnyElement {
    if t.speed <= 0.01 {
        return d.into_any_element();
    }
    let over = if t.calm { 0. } else { 1.3 };
    d.with_animation(id, Animation::new(t.ms(ms)), move |d, k| {
        d.opacity(motion::back(k, 0.))
            .mt(px((1. - motion::back(k, over)) * 18.))
    })
    .into_any_element()
}

/// a sheet of the floating kind
pub fn sheet(t: &Theme) -> Div {
    div()
        .bg(t.float)
        .border_1()
        .border_color(t.border)
        .rounded(px((t.radius * 0.8).clamp(8., 24.)))
        .shadow(t.shadow())
        .text_color(t.fg)
        .occlude()
}
