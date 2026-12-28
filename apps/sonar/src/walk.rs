//! walks through the window as a hand would
use core::prelude::v1::test;

use coral::testing::{press, tree, until, wait, window};
use gpui::*;

#[gpui::test]
fn tasks(cx: &mut TestAppContext) {
    use crate::tasks::Tasks;
    let d = tree("tasks");
    let p = d.join("walk-sleeper");
    std::fs::copy("/usr/bin/sleep", &p).unwrap();
    let mut child = std::process::Command::new(&p).arg("60").spawn().unwrap();
    let (f, cx) = window(cx, Tasks::new);
    until(cx, &f, "the sleeper", |f| {
        f.has("walk-sleeper").is_some() && f.full()
    });
    press(cx, "tab-1");
    press(cx, "tab-0");
    f.update(cx, |f, _| {
        let p = f.has("walk-sleeper");
        f.pick(p)
    });
    cx.simulate_keystrokes("delete");
    wait(cx, 60);
    assert!(child.try_wait().unwrap().is_none(), "it was asked first");
    cx.simulate_keystrokes("enter");
    wait(cx, 200);
    assert!(child.try_wait().unwrap().is_some());
}
