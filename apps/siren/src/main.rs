//! Siren: films and music
mod bus;
mod mpv;
mod view;
#[cfg(test)]
mod walk;
mod window;

use coral::{app, kit, model, motion, store};
use gpui::*;
use window::{Memory, Player};

fn main() {
    let args = app::args(
        "reef-siren [FILE, FOLDER or ADDRESS...]   the player that runs already takes them",
    );
    let what: Vec<String> = args
        .into_iter()
        .filter(|a| !a.starts_with("--"))
        .map(|a| {
            if a.contains("://") {
                a
            } else {
                let p = model::expand(&a);
                std::path::absolute(&p).unwrap_or(p).display().to_string()
            }
        })
        .collect();
    if bus::pass(&what) {
        return;
    }
    let old = store::state_home().join("shell-player");
    store::adopt(&old.join("seen"), &store::state_dir("siren").join("seen"));
    if store::adopt(&old.join("memory.json"), &window::memory_file()) {
        // the player of that name had its languages built in
        let mut m: Memory = store::read(&window::memory_file());
        m.subtitles = "ru,rus,en,eng".into();
        store::write(&window::memory_file(), &m);
    }
    let (tx, rx) = async_channel::unbounded();
    let say = bus::begin(tx);
    gpui_platform::application()
        .with_assets(kit::Assets)
        .run(move |cx| {
            coral::begin(cx);
            motion::wear(motion::Style::default());
            cx.set_cursor_hide_mode(CursorHideMode::Never);
            let mem: Memory = store::read(&window::memory_file());
            let (w, h) = mem.size.unwrap_or((1060., 680.));
            let o = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(w), px(h)),
                })),
                titlebar: None,
                app_id: Some(app::id("siren")),
                window_background: WindowBackgroundAppearance::Transparent,
                window_decorations: Some(WindowDecorations::Server),
                window_min_size: Some(size(px(420.), px(300.))),
                ..Default::default()
            };
            let t = cx.open_window(o, move |w, cx| {
                let v = cx.new(|cx| Player::new(what, mem, Some(say), Some(rx), w, cx));
                let me = v.downgrade();
                w.on_window_should_close(cx, move |w, cx| {
                    me.update(cx, |s, _| s.bye(w)).ok();
                    true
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
