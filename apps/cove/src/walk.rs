//! walks through the window as a hand would
use core::prelude::v1::test;
use std::time::Duration;

use coral::testing::{press, tree, until, wait, window};
use gpui::*;

#[gpui::test]
fn store(cx: &mut TestAppContext) {
    use crate::store::Store;
    tree("store");
    let (f, cx) = window(cx, |w, cx| Store::new(Default::default(), w, cx));
    until(cx, &f, "the lists", |f| f.is_ready());
    wait(cx, 60);
    cx.simulate_input("vlc");
    wait(cx, 60);
    assert_eq!(f.read_with(cx, |f, _| f.names())[0], "vlc");
    f.update(cx, |f, cx| f.first(cx));
    until(cx, &f, "what it needs", |f| f.known());
    wait(cx, 60);
    cx.simulate_keystrokes("escape");
    // flathub, when its catalog is here: searched apart, and one of its programs with its sizes
    wait(cx, 60);
    press(cx, "from-2");
    if f.read_with(cx, |f, _| !f.names().is_empty()) {
        assert!(
            f.read_with(cx, |f, _| f.names())
                .iter()
                .all(|n| n.contains('.'))
        );
        f.update(cx, |f, cx| {
            f.wish(
                crate::store::want(&[
                    "--flatpak".into(),
                    "--show".into(),
                    "org.videolan.VLC".into(),
                ]),
                cx,
            )
        });
        assert_eq!(
            f.read_with(cx, |f, _| f.state()),
            (0, 2, Some("org.videolan.VLC".into()))
        );
        until(cx, &f, "its sizes", |f| f.known());
        wait(cx, 60);
        cx.simulate_keystrokes("escape");
        assert!(
            f.read_with(cx, |f, _| f.names())
                .contains(&"com.spotify.Client".to_string())
        );
    }
    press(cx, "from-0");
    // the hub asks for a page
    f.update(cx, |f, cx| {
        f.wish(crate::store::want(&["--tab".into(), "updates".into()]), cx)
    });
    wait(cx, 60);
    assert_eq!(f.read_with(cx, |f, _| f.state()).0, 2);
    for t in ["tab-1", "tab-2", "tab-0", "cat-0"] {
        if cx.debug_bounds(t).is_some() {
            press(cx, t)
        }
    }
}

/// a small program of flathub comes and goes: FLATPAK_TRY=its.id, and it must not be installed
#[gpui::test]
#[ignore]
fn flatpak_comes_and_goes(cx: &mut TestAppContext) {
    use crate::store::{Store, want};
    let id = std::env::var("FLATPAK_TRY").unwrap();
    tree("flatpak");
    let i = id.clone();
    let (f, cx) = window(cx, |w, cx| Store::new(want(&["--show".into(), i]), w, cx));
    until(cx, &f, "its sizes", |f| f.is_ready() && f.known());
    assert!(!f.read_with(cx, |f, _| f.has(&id)));
    wait(cx, 60);
    press(cx, "install");
    press(cx, "ask-yes");
    for _ in 0..40 {
        if f.read_with(cx, |f, _| f.has(&id)) {
            break;
        }
        std::thread::sleep(Duration::from_secs(2));
        wait(cx, 60)
    }
    until(cx, &f, "it is installed", |f| f.has(&id));
    wait(cx, 60);
    press(cx, "remove");
    press(cx, "ask-yes");
    until(cx, &f, "it is gone", |f| f.idle() && !f.has(&id));
}
