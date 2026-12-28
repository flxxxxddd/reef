//! what the programs of Reef share: colours, movement, buttons, fields, menus, files and their small pictures
pub mod app;
pub mod area;
pub mod desktop;
pub mod input;
pub mod kit;
pub mod menu;
pub mod model;
pub mod motion;
pub mod store;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
pub mod text;
pub mod theme;
pub mod thumbs;
pub mod trash;
pub mod win;

use std::time::Duration;

use gpui::App;
use notify::Watcher;

/// the colours, which follow the desktop and the theme file from now on, and the threads that make small pictures
pub fn begin(cx: &mut App) {
    theme::fonts(cx);
    theme::appearance(cx.window_appearance());
    cx.set_global(theme::Theme::load());
    let made = thumbs::begin();
    cx.spawn(async move |cx| {
        while let Ok((k, i)) = made.recv().await {
            cx.update(|cx| {
                thumbs::Thumbs::put(k, i, cx);
                while let Ok((k, i)) = made.try_recv() {
                    thumbs::Thumbs::put(k, i, cx)
                }
                cx.refresh_windows()
            });
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
        }
    })
    .detach();
    let (tx, rx) = async_channel::unbounded::<()>();
    let mut w = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
        if e.is_ok_and(|e| {
            !matches!(e.kind, notify::EventKind::Access(_))
                && e.paths.iter().any(|p| {
                    ["look.json", "quickshell-shell.json", "theme.json"]
                        .iter()
                        .any(|n| p.ends_with(n))
                })
        }) {
            tx.try_send(()).ok();
        }
    })
    .ok();
    if let Some(w) = &mut w {
        for d in [
            store::state_home(),
            store::state_home().join("rice"),
            store::config_home().join("reef"),
        ] {
            w.watch(&d, notify::RecursiveMode::NonRecursive).ok();
        }
    }
    cx.spawn(async move |cx| {
        let _w = w;
        while rx.recv().await.is_ok() {
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            while rx.try_recv().is_ok() {}
            cx.update(|cx| cx.set_global(theme::Theme::load()));
        }
    })
    .detach();
}

/// slow work away from the window
pub fn off<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> impl Future<Output = R> {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        tx.send_blocking(f()).ok();
    });
    async move { rx.recv().await.expect("the worker is gone") }
}
