//! walks through the window as a hand would
use core::prelude::v1::test;

use coral::testing::{press, tree, until, wait, window};
use gpui::*;

#[gpui::test]
fn fonts(cx: &mut TestAppContext) {
    use crate::fonts::Fonts;
    let d = tree("fonts");
    let f = String::from_utf8(
        std::process::Command::new("fc-match")
            .args(["--format", "%{file}", "JetBrainsMono Nerd Font"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let p = d.join("one.ttf");
    std::fs::copy(f, &p).unwrap();
    let (f, cx) = window(cx, |w, cx| Fonts::new(Some(p), w, cx));
    until(cx, &f, "the fonts", |f| f.state().0 > 5 && f.state().2);
    wait(cx, 60);
    press(cx, "one-back");
    press(cx, "kind-2");
    press(cx, "font-0");
    assert!(f.read_with(cx, |f, _| f.state().1.is_some() && !f.state().2));
}
