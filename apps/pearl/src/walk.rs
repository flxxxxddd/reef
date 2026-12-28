//! a hand that walks through the window: real presses on real buttons
use core::prelude::v1::test;
use std::path::PathBuf;
use std::time::Duration;

use coral::testing::tree;
use coral::{motion, theme::Theme};
use gpui::*;

use crate::edit::{Step, Tool};
use crate::window::{Memory, Mode, Photos};

fn wait(cx: &mut VisualTestContext) {
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(12));
        cx.executor().advance_clock(Duration::from_millis(12));
        cx.run_until_parked();
    }
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

fn press(cx: &mut VisualTestContext, name: &'static str) {
    let b = cx.debug_bounds(name).unwrap_or_else(|| panic!("no {name}"));
    cx.simulate_click(b.center(), Modifiers::default());
    wait(cx);
}

fn window<'a>(
    name: &str,
    cx: &'a mut TestAppContext,
) -> (PathBuf, Entity<Photos>, &'a mut VisualTestContext) {
    let d = tree(name);
    for (i, w) in [(1, 300), (2, 200), (10, 100)] {
        image::RgbaImage::from_pixel(w, 100, image::Rgba([200, 40, 40, 255]))
            .save(d.join(format!("p{i}.png")))
            .unwrap();
    }
    std::fs::write(d.join("words.txt"), "x").unwrap();
    std::fs::write(d.join("p20.png"), "not a picture").unwrap();
    cx.executor().allow_parking();
    cx.update(|cx| {
        cx.set_global(Theme::load());
        motion::wear(motion::Style {
            motion: 0,
            ..Default::default()
        })
    });
    let p = d.join("p2.png");
    let (f, cx) = cx.add_window_view(|w, cx| Photos::new(vec![p], Memory::default(), w, cx));
    cx.simulate_resize(size(px(1000.), px(700.)));
    wait(cx);
    (d, f, cx)
}

fn name(f: &Entity<Photos>, cx: &mut VisualTestContext) -> String {
    f.read_with(cx, |f, _| f.item().unwrap().name.clone())
}

#[gpui::test]
fn walks_and_turns(cx: &mut TestAppContext) {
    let (d, f, cx) = window("walks", cx);
    assert_eq!(
        (name(&f, cx), f.read_with(cx, |f, _| f.items.len())),
        ("p2.png".into(), 4)
    );
    cx.simulate_keystrokes("right");
    wait(cx);
    assert_eq!(name(&f, cx), "p10.png");
    press(cx, "prev");
    assert_eq!(name(&f, cx), "p2.png");
    press(cx, "next");
    press(cx, "next");
    // broken, and still alive
    assert!(f.read_with(cx, |f, _| f.shown().is_some_and(|s| s.is_none())));
    cx.simulate_keystrokes("home");
    wait(cx);
    press(cx, "turn");
    assert_eq!(
        f.read_with(cx, |f, _| f.shot().map(|s| (s.w, s.h))),
        Some((100, 300))
    );
    // it does not go away with the change unasked
    cx.simulate_keystrokes("right");
    wait(cx);
    assert!(name(&f, cx) == "p1.png" && f.read_with(cx, |f, _| f.ask.is_some()));
    cx.simulate_keystrokes("enter");
    wait(cx);
    wait(cx);
    assert_eq!(
        (
            name(&f, cx),
            image::image_dimensions(d.join("p1.png")).unwrap()
        ),
        ("p2.png".into(), (100, 300))
    );
    std::fs::remove_dir_all(d).ok();
}

#[gpui::test]
fn crops_and_draws(cx: &mut TestAppContext) {
    let (d, f, cx) = window("crops", cx);
    press(cx, "crop");
    let c = f.read_with(cx, |f, _| f.stage.get().center());
    let k = f.read_with(cx, |f, _| f.fit());
    // the right side of the frame, pulled to the middle
    cx.simulate_mouse_down(
        c + point(px(100. * k), px(0.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(c, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(c, MouseButton::Left, Modifiers::default());
    cx.simulate_keystrokes("enter");
    wait(cx);
    assert_eq!(
        f.read_with(cx, |f, _| f.shot().map(|s| (s.w, s.h))),
        Some((100, 100))
    );
    press(cx, "draw");
    assert!(f.read_with(cx, |f, _| f.mode == Mode::Draw));
    for t in [
        Tool::Pen,
        Tool::Marker,
        Tool::Arrow,
        Tool::Box,
        Tool::Oval,
        Tool::Hide,
    ] {
        f.update(cx, |f, _| f.tool = t);
        cx.simulate_mouse_down(c, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(
            c + point(px(20.), px(12.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_up(
            c + point(px(20.), px(12.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        wait(cx);
    }
    assert!(f.read_with(cx, |f, _| f.steps.len() == 7
        && f.wet.is_empty()
        && matches!(f.steps[1], Step::Draw(_))));
    cx.simulate_keystrokes("ctrl-z");
    wait(cx);
    cx.simulate_keystrokes("ctrl-shift-s");
    wait(cx);
    wait(cx);
    assert_eq!(
        (name(&f, cx), f.read_with(cx, |f, _| f.steps.len())),
        ("p2 (2).png".into(), 0)
    );
    assert_eq!(
        image::image_dimensions(d.join("p2 (2).png")).unwrap(),
        (100, 100)
    );
    assert_eq!(
        image::image_dimensions(d.join("p2.png")).unwrap(),
        (200, 100)
    );
    std::fs::remove_dir_all(d).ok();
}

#[gpui::test]
fn the_trash_gives_back(cx: &mut TestAppContext) {
    let (d, f, cx) = window("trash", cx);
    press(cx, "trash");
    assert!(!d.join("p2.png").exists());
    assert_eq!(name(&f, cx), "p10.png");
    cx.simulate_keystrokes("ctrl-z");
    wait(cx);
    assert!(d.join("p2.png").exists());
    assert_eq!(name(&f, cx), "p2.png");
    press(cx, "export");
    press(cx, "kind-1");
    cx.simulate_keystrokes("enter");
    wait(cx);
    wait(cx);
    assert!(
        d.join("p2 (2).png").exists()
            && f.read_with(cx, |f, _| f.work.is_none() && f.export.is_none())
    );
    press(cx, "info");
    press(cx, "more");
    assert!(f.read_with(cx, |f, _| f.menu.is_some()));
    cx.simulate_keystrokes("escape");
    // closer, and back
    f.update(cx, |f, cx| {
        let c = f.stage.get().center();
        f.zoom_to(3., Some(c + point(px(40.), px(0.))), cx);
        assert!((f.inside(c + point(px(40.), px(0.))).0 - (100. + 40. / f.fit())).abs() < 60.)
    });
    wait(cx);
    std::fs::remove_dir_all(d).ok();
}
