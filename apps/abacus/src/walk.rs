//! walks through the window as a hand would
use core::prelude::v1::test;

use coral::testing::{press, tree, wait, window};
use gpui::*;

#[gpui::test]
fn calculator(cx: &mut TestAppContext) {
    use crate::calc::Calc;
    tree("calc");
    let (f, cx) = window(cx, |w, cx| Calc::new(None, w, cx));
    for k in ["key-1", "key-2", "key-×", "key-3"] {
        press(cx, k)
    }
    for _ in 0..40 {
        if f.read_with(cx, |f, cx| f.state(cx).1).is_some() {
            break;
        }
        wait(cx, 48)
    }
    assert_eq!(
        f.read_with(cx, |f, cx| f.state(cx)),
        ("12×3".into(), Some("36".into()), 0)
    );
    press(cx, "key-=");
    for _ in 0..40 {
        if f.read_with(cx, |f, cx| f.state(cx).2) == 1 {
            break;
        }
        wait(cx, 48)
    }
    assert_eq!(f.read_with(cx, |f, cx| f.state(cx)), ("36".into(), None, 1));
}
