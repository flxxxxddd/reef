//! walks through the window as a hand would
use core::prelude::v1::test;

use coral::testing::{press, tree, window};
use gpui::*;

#[gpui::test]
fn clock(cx: &mut TestAppContext) {
    use crate::clock::Clock;
    tree("clock");
    let (f, cx) = window(cx, Clock::new);
    let n = f.read_with(cx, |f, _| f.state().0);
    press(cx, "tab-1");
    press(cx, "alarm-new");
    press(cx, "h+-1");
    press(cx, "day-12");
    assert_eq!(f.read_with(cx, |f, _| f.state().1), 1);
    press(cx, "tab-2");
    let was = f.read_with(cx, |f, _| f.state().3);
    press(cx, "add+1 min");
    press(cx, "timer-go");
    let s = f.read_with(cx, |f, _| f.state());
    assert!(
        s.2 && s.3 >= was + 55 && s.3 <= was + 60 && s.0 == n,
        "{s:?}"
    );
    press(cx, "timer-no");
    press(cx, "tab-3");
    press(cx, "watch-go");
    press(cx, "lap");
    assert_eq!(f.read_with(cx, |f, _| f.state().4), 1);
}
