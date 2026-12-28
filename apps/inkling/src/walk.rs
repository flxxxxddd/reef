//! walks through the window as a hand would
use core::prelude::v1::test;
use std::time::Duration;

use coral::testing::{press, tree, until, wait, window};
use gpui::*;

#[gpui::test]
fn notes(cx: &mut TestAppContext) {
    use crate::notes::Notes;
    let d = tree("notes");
    std::fs::create_dir_all(d.join("deep/.hidden")).unwrap();
    std::fs::write(d.join("deep/old.md"), "# Whales\n- [ ] look\n").unwrap();
    std::fs::write(d.join("deep/.hidden/no.md"), "no").unwrap();
    let q = d.clone();
    let (f, cx) = window(cx, |w, cx| Notes::new(Some(q), false, w, cx));
    assert_eq!(
        f.read_with(cx, |f, _| (f.count(), f.path())),
        (1, Some(d.join("deep/old.md")))
    );
    cx.simulate_keystrokes("ctrl-n");
    cx.simulate_input("- [ ] milk");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("хлеб");
    cx.simulate_keystrokes("shift-home ctrl-z enter enter");
    cx.simulate_input("end");
    until(cx, &f, "it is written", |f| f.quiet());
    let p = f.read_with(cx, |f, _| f.path()).unwrap();
    let t = std::fs::read_to_string(&p).unwrap();
    assert!(t.starts_with("- [ ] milk\n") && t.ends_with("end"), "{t:?}");
    // up and down go by lines, and the box is ticked
    cx.simulate_keystrokes("ctrl-home down up end");
    cx.simulate_input("!");
    until(cx, &f, "again", |f| f.quiet());
    assert!(
        std::fs::read_to_string(&p)
            .unwrap()
            .starts_with("- [ ] milk!\n")
    );
    // another program writes: it is seen
    std::thread::sleep(Duration::from_millis(30));
    std::fs::write(&p, "from outside").unwrap();
    for _ in 0..80 {
        cx.executor().advance_clock(Duration::from_millis(500));
        wait(cx, 24);
        if f.read_with(cx, |f, cx| f.written(cx)) == "from outside" {
            break;
        }
    }
    assert_eq!(f.read_with(cx, |f, cx| f.written(cx)), "from outside");
    press(cx, "throw");
    assert!(!p.exists());
}
