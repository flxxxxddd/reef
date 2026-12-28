//! how a small program starts: one window that remembers its size, and an end when it is closed
use std::path::PathBuf;

use gpui::*;
use serde::{Deserialize, Serialize};

use crate::win::Win;
use crate::{kit, model, motion, store};

/// what every window of ours says about itself to the desktop: the name of its menu entry
pub fn id(name: &str) -> String {
    format!("cloud.cyka.reef.{name}")
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Size {
    size: Option<(f32, f32)>,
}

/// opens `app` in a window of its own and stays until it is closed; `wide` and `high` are for the first time
pub fn run<V: Win>(
    app: &'static str,
    wide: f32,
    high: f32,
    make: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
) {
    gpui_platform::application()
        .with_assets(kit::Assets)
        .run(move |cx| {
            crate::begin(cx);
            motion::wear(motion::Style::default());
            let file = store::state_dir(app).join("window.json");
            let (w, h) = store::read::<Size>(&file).size.unwrap_or((wide, high));
            let o = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(w), px(h)),
                })),
                titlebar: None,
                app_id: Some(id(app)),
                window_background: WindowBackgroundAppearance::Transparent,
                window_decorations: Some(WindowDecorations::Server),
                window_min_size: Some(size(px(340.), px(320.))),
                ..Default::default()
            };
            let t = cx.open_window(o, move |w, cx| {
                let v = cx.new(|cx| {
                    // however it is closed, its size is kept
                    cx.observe_window_bounds(w, move |_, w, _| {
                        if !w.is_fullscreen() {
                            let s = w.viewport_size();
                            store::write(
                                &file,
                                &Size {
                                    size: Some((f32::from(s.width), f32::from(s.height))),
                                },
                            )
                        }
                    })
                    .detach();
                    make(w, cx)
                });
                let me = v.downgrade();
                w.on_window_should_close(cx, move |w, cx| {
                    me.update(cx, |s, cx| s.may_close(w, cx)).unwrap_or(true)
                });
                v
            });
            cx.spawn(async move |_| {
                if let Err(e) = t.await {
                    eprintln!("no window: {e}");
                    std::process::exit(1)
                }
            })
            .detach();
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();
        });
}

/// the words after the name of the program; `--help` and `--version` are answered here
pub fn args(help: &str) -> Vec<String> {
    let v: Vec<String> = std::env::args().skip(1).filter(|a| !a.is_empty()).collect();
    if v.iter().any(|a| a == "--help" || a == "-h") {
        println!("{help}");
        std::process::exit(0)
    }
    if v.iter().any(|a| a == "--version") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        std::process::exit(0)
    }
    v
}

/// paths and `file://` addresses, whole
pub fn paths(v: &[String]) -> Vec<PathBuf> {
    v.iter()
        .map(|a| model::from_uri(a).unwrap_or_else(|| model::expand(a)))
        .map(|p| std::path::absolute(&p).unwrap_or(p))
        .collect()
}
