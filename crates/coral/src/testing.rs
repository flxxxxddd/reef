//! a hand that walks through the windows in the tests: real presses on real buttons
use std::path::PathBuf;
use std::time::Duration;

use gpui::*;

use crate::win::Win;
use crate::{motion, theme::Theme};

/// lets time pass, for the window and for the threads behind it
pub fn wait(cx: &mut VisualTestContext, ms: u64) {
    for _ in 0..ms / 12 {
        std::thread::sleep(Duration::from_millis(12));
        cx.executor().advance_clock(Duration::from_millis(12));
        cx.run_until_parked();
    }
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

pub fn until<V: 'static>(
    cx: &mut VisualTestContext,
    f: &Entity<V>,
    what: &str,
    ok: impl Fn(&V) -> bool,
) {
    for _ in 0..150 {
        if f.read_with(cx, |f, _| ok(f)) {
            return;
        }
        wait(cx, 48)
    }
    panic!("it never came: {what}");
}

/// a click in the middle of what carries this name
pub fn press(cx: &mut VisualTestContext, name: &'static str) {
    let b = cx.debug_bounds(name).unwrap_or_else(|| panic!("no {name}"));
    cx.simulate_click(b.center(), Modifiers::default());
    wait(cx, 60);
}

/// an empty folder for one test. The first call gives the whole process a home and a trash of its own, never the real ones
pub fn tree(name: &str) -> PathBuf {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let base = std::env::temp_dir().join(format!("reef-test-{}", std::process::id()));
    // SAFETY: once, before any test reads them
    ONCE.call_once(|| unsafe {
        for (k, d) in [
            ("HOME", "home"),
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_STATE_HOME", "state"),
            ("XDG_CACHE_HOME", "cache"),
        ] {
            std::env::set_var(k, base.join(d))
        }
        std::env::set_var("REEF_ONE_TRASH", "1");
    });
    std::fs::create_dir_all(base.join("home")).unwrap();
    let d = base.join(name);
    std::fs::remove_dir_all(&d).ok();
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// a window that nobody sees, with its movement off
pub fn window<V: Win>(
    cx: &mut TestAppContext,
    make: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> (Entity<V>, &mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        cx.set_global(Theme::load());
        motion::wear(motion::Style {
            motion: 0,
            ..Default::default()
        })
    });
    let (f, cx) = cx.add_window_view(|w, cx| make(w, cx));
    cx.simulate_resize(size(px(1100.), px(740.)));
    wait(cx, 60);
    (f, cx)
}
