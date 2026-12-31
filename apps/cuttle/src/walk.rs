//! walks through the window as a hand would
use core::prelude::v1::test;

use coral::testing::{press, tree, wait, window};
use gpui::*;

use crate::colour::{Colour, Form, read};
use crate::picker::{Hunt, Pane, Took};
use crate::screen::Shot;
use crate::window::Cuttle;

fn c(t: &str) -> Colour {
    read(t).unwrap()
}

/// one after another: all tests of a program share the files of one home
pub fn turn() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let g = ONE.lock().unwrap_or_else(|e| e.into_inner());
    tree("cuttle");
    std::fs::remove_file(coral::store::state_dir("cuttle").join("colours.json")).ok();
    g
}

#[gpui::test]
fn cuttle(cx: &mut TestAppContext) {
    let _one = turn();
    let (f, cx) = window(cx, |w, cx| Cuttle::new(vec![], w, cx));
    let now = |cx: &mut VisualTestContext| f.read_with(cx, |f, _| f.now.hex());
    let clip = |cx: &mut VisualTestContext| cx.read_from_clipboard().and_then(|i| i.text());

    // typed, and seen while it is typed
    cx.simulate_keystrokes("/");
    cx.simulate_input("hsl(210, 50%, 40%)");
    assert_eq!(now(cx), "#336699");
    cx.simulate_keystrokes("enter");
    cx.simulate_keystrokes("/");
    cx.simulate_input("nonsense");
    assert!(f.read_with(cx, |f, _| f.odd));
    assert_eq!(now(cx), "#336699");
    cx.simulate_keystrokes("escape");
    assert!(!f.read_with(cx, |f, _| f.odd));

    // copied: by a click, by a number, by the letter for the one that is always taken
    press(cx, "form-rgb");
    assert_eq!(clip(cx).as_deref(), Some("rgb(51, 102, 153)"));
    cx.simulate_keystrokes("3");
    assert_eq!(clip(cx).as_deref(), Some("hsl(210, 50%, 40%)"));
    f.update(cx, |f, cx| f.first(Form::Oklch, cx));
    cx.simulate_keystrokes("c");
    assert!(clip(cx).unwrap().starts_with("oklch("));
    f.update(cx, |f, cx| f.first(Form::Hex, cx));

    // pasted
    cx.write_to_clipboard(ClipboardItem::new_string("color: teal;".into()));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(now(cx), "#336699");
    cx.write_to_clipboard(ClipboardItem::new_string("teal;\n".into()));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(now(cx), "#008080");

    // the past, by its places and by the arrows
    assert_eq!(
        f.read_with(cx, |f, _| f.kept.past.clone()),
        [c("teal"), c("#369")]
    );
    press(cx, "past-1");
    assert_eq!(now(cx), "#336699");
    cx.simulate_keystrokes("right");
    assert_eq!(now(cx), "#008080");
    cx.simulate_keystrokes("left");
    assert_eq!(now(cx), "#336699");

    // a slider: its two ends, and a hue that does not get lost on the way through grey
    press(cx, "model-1");
    let b = cx.debug_bounds("rail-1").unwrap();
    let (l, r) = (
        point(b.left() + px(1.), b.center().y),
        point(b.right() - px(1.), b.center().y),
    );
    cx.simulate_mouse_down(b.center(), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(l, Some(MouseButton::Left), Modifiers::default());
    assert_eq!(now(cx), "#666666");
    cx.simulate_mouse_move(r, Some(MouseButton::Left), Modifiers::default());
    assert_eq!(now(cx), "#0066cc");
    cx.simulate_mouse_up(r, MouseButton::Left, Modifiers::default());
    assert_eq!(f.read_with(cx, |f, _| f.held), None);

    // palettes: one of its own, one with a name, one made from a colour
    cx.simulate_keystrokes("k k tab");
    wait(cx, 60);
    f.read_with(cx, |f, cx| {
        assert_eq!(f.kept.page, 1);
        assert_eq!(f.kept.palettes[0].colours, [c("#0066cc")]);
        assert!(f.name.read(cx).text().is_empty())
    });
    f.update_in(cx, |f, w, cx| {
        let h = f.name.read(cx).focus.clone();
        w.focus(&h, cx)
    });
    cx.simulate_input("the sea");
    cx.simulate_keystrokes("enter");
    wait(cx, 60);
    press(cx, "add-1");
    press(cx, "family-4");
    press(cx, "kin-4-1");
    let kept = f.read_with(cx, |f, _| f.kept.palettes.clone());
    assert_eq!(
        (kept[1].name.as_str(), kept[1].colours.len()),
        ("the sea", 1)
    );
    assert_eq!((kept.len(), kept[2].colours.len()), (3, 3));
    assert_ne!(now(cx), "#0066cc");

    // contrast: the colour is the text or what is behind it
    cx.simulate_keystrokes("tab");
    wait(cx, 60);
    f.update(cx, |f, cx| f.chosen(c("#777777"), cx));
    press(cx, "slot-1");
    f.update(cx, |f, cx| f.chosen(c("white"), cx));
    press(cx, "slot-0");
    assert_eq!(now(cx), "#777777");
    press(cx, "until-AA");
    assert_eq!(now(cx), "#767676");
    cx.simulate_keystrokes("x");
    assert_eq!(now(cx), "#ffffff");
    assert_eq!(f.read_with(cx, |f, _| f.kept.pair[1]), c("#767676"));

    // a later start talks to this one
    f.update(cx, |f, cx| {
        f.told(&["--took".into(), "#123456".into()], cx);
        f.told(&["rgb(1,".into(), "2,".into(), "3)".into()], cx)
    });
    assert_eq!(now(cx), "#010203");
    assert_eq!(f.read_with(cx, |f, _| f.kept.past[1]), c("#123456"));

    // all of it is still there the next time
    let was = f.read_with(cx, |f, _| f.kept.clone());
    let (g, cx) = cx.add_window_view(|w, cx| Cuttle::new(vec![], w, cx));
    assert_eq!(g.read_with(cx, |g, _| g.kept.clone()), was);
    assert_eq!(g.read_with(cx, |g, _| g.now.hex()), "#010203");
}

/// a narrow window has everything too
#[gpui::test]
fn narrow(cx: &mut TestAppContext) {
    let _one = turn();
    let (f, cx) = window(cx, |w, cx| Cuttle::new(vec![c("teal")], w, cx));
    cx.simulate_resize(size(px(360.), px(1400.)));
    wait(cx, 60);
    press(cx, "form-rgb");
    let b = cx.debug_bounds("form-rgb").unwrap();
    assert!(b.right() <= px(360.) && b.size.width > px(280.));
    assert_eq!(f.read_with(cx, |f, _| f.now.hex()), "#008080");
}

/// every dot has a colour of its own: red tells the column, green the row
fn shot(wide: usize, high: usize) -> Shot {
    let dots = (0..wide * high)
        .flat_map(|i| [77, (i / wide) as u8, (i % wide) as u8, 255])
        .collect();
    Shot {
        name: "A-1".into(),
        wide,
        high,
        dots,
    }
}

#[gpui::test]
fn picking(cx: &mut TestAppContext) {
    let _one = turn();
    let (tx, rx) = async_channel::unbounded();
    // twice as many dots as the window has, as on a screen with a scale of 2
    let hunt = cx.new(|_| Hunt::new(vec![shot(200, 120)], tx));
    cx.executor().allow_parking();
    cx.update(|cx| cx.set_global(coral::theme::Theme::load()));
    let h = hunt.clone();
    let (_, cx) = cx.add_window_view(|w, cx| Pane::new(h, 0, w, cx));
    cx.simulate_resize(size(px(100.), px(60.)));
    let state = |cx: &mut VisualTestContext| hunt.read_with(cx, |h, _| h.state());
    let took = |x: u8, y: u8, more| Took {
        colour: [x, y, 77].into(),
        more,
    };
    let none = Modifiers::default();

    // nothing is under the pointer before it comes
    cx.simulate_keystrokes("enter");
    assert!(rx.try_recv().is_err());
    cx.simulate_mouse_move(point(px(30.25), px(20.75)), None, none);
    assert_eq!(state(cx).0, Some((60, 41)));

    // shift goes on, and keys go dot by dot and stop at the edge
    cx.simulate_click(point(px(30.25), px(20.75)), Modifiers::shift());
    assert_eq!(rx.try_recv(), Ok(took(60, 41, true)));
    cx.simulate_keystrokes("left up up shift-right");
    assert_eq!(state(cx).0, Some((69, 39)));
    for _ in 0..20 {
        cx.simulate_keystrokes("shift-right")
    }
    assert_eq!(state(cx).0, Some((199, 39)));

    // the wheel brings it closer, up to a limit
    let was = state(cx).1;
    cx.simulate_keystrokes("+");
    assert!(state(cx).1 < was);
    cx.simulate_keystrokes("- - - - - - -");
    assert_eq!(state(cx).1, 31);

    // the last dot of the screen, and with it the end
    cx.simulate_click(point(px(99.9), px(59.9)), none);
    assert_eq!(rx.try_recv(), Ok(took(199, 119, false)));
    assert_eq!((state(cx).2, state(cx).3), (2, true));
}

#[test]
fn the_glass() {
    let s = shot(40, 40);
    let g = crate::picker::glass(&s, 20, 10, 5, 10);
    let at = |x, y| {
        let p = g.get_pixel(x, y).0;
        [p[2], p[1], p[0]]
    };
    assert_eq!(g.dimensions(), (50, 50));
    // the one in the middle, and the first of its corners
    assert_eq!((at(25, 25), at(5, 5)), ([20, 10, 77], [18, 8, 77]));
    // beyond the edge there is nothing
    let g = crate::picker::glass(&s, 0, 0, 5, 10);
    assert_eq!(g.get_pixel(5, 5).0, [28, 24, 24, 255]);
    assert_eq!(g.get_pixel(25, 25).0, [77, 0, 0, 255]);
}
