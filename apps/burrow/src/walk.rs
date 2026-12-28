//! a hand that walks through the window: real presses on real buttons.
//! The window of the tests can't be moved and says so loudly, so a press that falls through a button to the bar is found too
use core::prelude::v1::test;
use std::path::PathBuf;
use std::time::Duration;

use gpui::*;

use crate::cmd::Cmd;
use crate::files::{Conf, Files, Mem, Place};
use crate::settings::{Memory, Settings};
use crate::theme::Theme;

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

fn tree(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("files-walk-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&d).ok();
    std::fs::create_dir_all(d.join("one/two")).unwrap();
    std::fs::write(d.join("one/two/deep.txt"), "x").unwrap();
    std::fs::write(d.join("one/near.txt"), "x").unwrap();
    d
}

fn window(d: PathBuf, cx: &mut TestAppContext) -> (Entity<Files>, &mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        cx.set_global(Theme::load());
        cx.set_global(Conf(Settings {
            motion: 0,
            ..Settings::default()
        }));
        cx.set_global(Mem(Memory::default()));
        crate::motion::wear(
            Settings {
                motion: 0,
                ..Settings::default()
            }
            .style(),
        );
    });
    let (f, cx) = cx.add_window_view(|w, cx| Files::new(vec![Place::Dir(d)], vec![], None, w, cx));
    cx.simulate_resize(size(px(1200.), px(760.)));
    wait(cx);
    (f, cx)
}

fn at(f: &Entity<Files>, cx: &mut VisualTestContext) -> Place {
    f.read_with(cx, |f, _| f.pane().at.clone())
}

#[gpui::test]
fn back_and_forth(cx: &mut TestAppContext) {
    let d = tree("back");
    let (f, cx) = window(d.clone(), cx);
    f.update(cx, |f, cx| f.go(Place::Dir(d.join("one")), cx));
    wait(cx);
    f.update(cx, |f, cx| f.go(Place::Dir(d.join("one/two")), cx));
    wait(cx);
    assert_eq!(f.read_with(cx, |f, _| f.pane().order.len()), 1);
    press(cx, "tool-Back");
    assert_eq!(at(&f, cx), Place::Dir(d.join("one")));
    press(cx, "tool-Back");
    assert_eq!(at(&f, cx), Place::Dir(d.clone()));
    press(cx, "tool-Forward");
    assert_eq!(at(&f, cx), Place::Dir(d.join("one")));
    press(cx, "tool-Up");
    assert_eq!(at(&f, cx), Place::Dir(d.clone()));
    press(cx, "view-List");
    assert!(f.read_with(cx, |f, _| f.pane().look.view == crate::model::View::List));
    press(cx, "all");
    assert!(f.read_with(cx, |f, _| f.menu.is_some()));
    std::fs::remove_dir_all(d).ok();
}

#[gpui::test]
fn a_search_leaves_no_trace(cx: &mut TestAppContext) {
    let d = tree("search");
    let (f, cx) = window(d.clone(), cx);
    f.update(cx, |f, cx| f.go(Place::Dir(d.join("one")), cx));
    wait(cx);
    cx.update(|w, cx| f.update(cx, |f, cx| f.run(Cmd::Search, w, cx)));
    cx.simulate_input("deep");
    wait(cx);
    assert!(matches!(at(&f, cx), Place::Search { .. }));
    assert_eq!(f.read_with(cx, |f, _| f.pane().order.len()), 1);
    press(cx, "end-search");
    assert_eq!(at(&f, cx), Place::Dir(d.join("one")));
    press(cx, "tool-Back");
    assert_eq!(at(&f, cx), Place::Dir(d.clone()));
    std::fs::remove_dir_all(d).ok();
}

/// nothing of the old folder may be there to click on while the new one is read
#[gpui::test]
fn the_old_files_are_gone_at_once(cx: &mut TestAppContext) {
    let d = tree("gone");
    let (f, cx) = window(d.clone(), cx);
    assert_eq!(f.read_with(cx, |f, _| f.pane().order.len()), 1);
    f.update(cx, |f, cx| {
        f.go(Place::Dir(d.join("one")), cx);
        assert!(f.pane().order.is_empty())
    });
    wait(cx);
    assert_eq!(f.read_with(cx, |f, _| f.pane().order.len()), 2);
    std::fs::remove_dir_all(d).ok();
}

#[gpui::test]
fn every_window_opens_and_closes(cx: &mut TestAppContext) {
    let d = tree("dialogs");
    let (f, cx) = window(d.clone(), cx);
    // with movement, as people see it
    cx.update(|_, cx| {
        crate::files::set_conf(cx, |c| {
            c.motion = 2;
            c.folder_hue = Some(214.);
            c.inspector = true
        })
    });
    for c in [Cmd::Settings, Cmd::Keys, Cmd::Connect] {
        cx.update(|w, cx| f.update(cx, |f, cx| f.run(c, w, cx)));
        wait(cx);
        assert!(f.read_with(cx, |f, _| f.dialog.is_some()));
        cx.simulate_keystrokes("escape");
        wait(cx);
        assert!(
            f.read_with(cx, |f, _| f.dialog.is_none() && f.leaving.is_none()),
            "{c:?}"
        );
    }
    for c in [
        Cmd::Palette,
        Cmd::NewTab,
        Cmd::Split,
        Cmd::List,
        Cmd::Columns,
        Cmd::Tree,
        Cmd::Grid,
        Cmd::Sidebar,
        Cmd::Sidebar,
        Cmd::Split,
        Cmd::PrevTab,
        Cmd::CloseTab,
    ] {
        cx.update(|w, cx| f.update(cx, |f, cx| f.run(c, w, cx)));
        wait(cx);
    }
    std::fs::remove_dir_all(d).ok();
}
