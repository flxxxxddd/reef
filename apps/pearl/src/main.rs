//! Pearl: looks at pictures and changes them a little
mod edit;
mod view;
#[cfg(test)]
mod walk;
mod window;

use coral::{app, kit, motion, store};
use gpui::*;
use window::{Memory, Photos};

fn main() {
    let mut args = app::args(
        "reef-pearl [PICTURE or FOLDER...]   one picture: with the others of its folder, several: only them",
    );
    args.retain(|a| !a.starts_with("--"));
    let paths = app::paths(&args);
    store::adopt(
        &store::state_home().join("shell-photos/memory.json"),
        &window::memory_file(),
    );
    gpui_platform::application()
        .with_assets(kit::Assets)
        .run(move |cx| {
            coral::begin(cx);
            motion::wear(motion::Style::default());
            let mem: Memory = store::read(&window::memory_file());
            let (w, h) = mem.size.unwrap_or((1180., 780.));
            let o = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(w), px(h)),
                })),
                titlebar: None,
                app_id: Some(app::id("pearl")),
                window_background: WindowBackgroundAppearance::Transparent,
                window_decorations: Some(WindowDecorations::Server),
                window_min_size: Some(size(px(480.), px(360.))),
                ..Default::default()
            };
            let t = cx.open_window(o, move |w, cx| {
                let v = cx.new(|cx| Photos::new(paths, mem, w, cx));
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
