//! walks through the window as a hand would
use core::prelude::v1::test;

use coral::testing::{press, tree, until, wait, window};
use gpui::*;

#[gpui::test]
fn books(cx: &mut TestAppContext) {
    use crate::book::Books;
    let d = tree("books");
    let p = d.join("three.pdf");
    std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/three.pdf"), &p).unwrap();
    // a small epub, by the hands of the system
    std::fs::create_dir_all(d.join("e/META-INF")).unwrap();
    std::fs::write(
        d.join("e/META-INF/container.xml"),
        "<container><rootfiles><rootfile full-path=\"o/c.opf\"/></rootfiles></container>",
    )
    .unwrap();
    std::fs::create_dir_all(d.join("e/o")).unwrap();
    std::fs::write(d.join("e/o/c.opf"), "<package><dc:title>Whales</dc:title><manifest><item id=\"a\" href=\"a%20b.xhtml\"/></manifest><spine><itemref idref=\"a\"/></spine></package>").unwrap();
    std::fs::write(
        d.join("e/o/a b.xhtml"),
        "<html><body><h1>First</h1><p>There she blows</p></body></html>",
    )
    .unwrap();
    assert!(
        std::process::Command::new("bsdtar")
            .args(["--format", "zip", "-cf"])
            .arg(d.join("w.epub"))
            .arg("-C")
            .arg(d.join("e"))
            .args(["META-INF", "o"])
            .status()
            .unwrap()
            .success()
    );
    let q = p.clone();
    let (f, cx) = window(cx, |w, cx| Books::new(vec![q], w, cx));
    until(cx, &f, "the pages", |f| f.ready());
    wait(cx, 60);
    cx.simulate_keystrokes("right");
    wait(cx, 60);
    assert_eq!(f.read_with(cx, |f, _| f.state()), (1, 1, 0));
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("brave");
    wait(cx, 60);
    assert_eq!(f.read_with(cx, |f, _| f.state()), (1, 2, 2));
    cx.simulate_keystrokes("escape");
    // a page kept, and words chosen by the mouse
    cx.simulate_keystrokes("h home");
    wait(cx, 60);
    let b = cx.debug_bounds("stage").unwrap();
    let at = |x: f32| {
        point(
            b.origin.x + b.size.width / 2. + px(x),
            b.origin.y + px(118.),
        )
    };
    cx.simulate_mouse_down(at(-300.), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(at(300.), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at(300.), MouseButton::Left, Modifiers::default());
    cx.simulate_keystrokes("h");
    wait(cx, 60);
    let m = f.read_with(cx, |f, _| f.marks());
    assert!(
        m.len() == 2 && m[0].page == 0 && m[0].text.contains("brave new") && m[1].page == 2,
        "{m:?}"
    );
    for t in ["side-tab-1", "side-tab-0", "dark", "larger"] {
        press(cx, t)
    }
    let e = d.join("w.epub");
    f.update(cx, |f, cx| f.open(e, cx));
    until(cx, &f, "the epub", |f| f.state().0 == 2);
    wait(cx, 60);
    cx.simulate_keystrokes("ctrl-w ctrl-w");
    until(cx, &f, "both on the shelf", |f| f.shelf_len() == 2);
}
