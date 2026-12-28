//! walks through the window as a hand would
use core::prelude::v1::test;
use std::time::Duration;

use coral::testing::{press, tree, until, wait, window};
use gpui::*;

#[gpui::test]
fn notes(cx: &mut TestAppContext) {
    use crate::notes::{Notes, Start};
    let d = tree("notes");
    std::fs::create_dir_all(d.join("deep/.hidden")).unwrap();
    std::fs::write(d.join("deep/old.md"), "# Whales\n- [ ] look\n").unwrap();
    std::fs::write(d.join("deep/.hidden/no.md"), "no").unwrap();
    let q = d.clone();
    let at = |d| Start {
        dir: Some(d),
        ..Default::default()
    };
    let (f, cx) = window(cx, |w, cx| Notes::new(at(q), w, cx));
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

#[gpui::test]
fn systems(cx: &mut TestAppContext) {
    use crate::notes::{Notes, Start, View};
    let d = tree("systems");
    let get = |n: &str| std::fs::read_to_string(d.join(n)).unwrap_or_else(|_| "-".into());
    std::fs::write(
        d.join("Whale.md"),
        "# Whale\n\nbig #sea\n\n## Food\nkrill\n",
    )
    .unwrap();
    std::fs::write(d.join("Boat.md"), "from a [[whale]]\n- [ ] paint\n").unwrap();
    let begin = Start {
        dir: Some(d.clone()),
        note: Some(d.join("Boat.md")),
        ..Default::default()
    };
    let (f, cx) = window(cx, |w, cx| Notes::new(begin, w, cx));
    until(cx, &f, "plugins have looked", |f| {
        !f.commands.is_empty() && f.panels.iter().any(|p| p.title == "To do")
    });
    // ctrl and enter goes where the link leads, and there is the way back
    cx.simulate_keystrokes(
        "ctrl-home right right right right right right right right right ctrl-enter",
    );
    assert_eq!(f.read_with(cx, |f, _| f.path()), Some(d.join("Whale.md")));
    wait(cx, 60);
    press(cx, "back-0");
    assert_eq!(f.read_with(cx, |f, _| f.path()), Some(d.join("Boat.md")));
    // a name is offered after [[
    cx.simulate_keystrokes("ctrl-end");
    cx.simulate_input("see [[wh");
    wait(cx, 40);
    cx.simulate_keystrokes("enter");
    cx.simulate_input(" and [[New one]]");
    until(cx, &f, "it is written", |f| f.quiet());
    assert!(get("Boat.md").ends_with("see [[Whale]] and [[New one]]"));
    // a note that nobody has written begins with a step into it
    cx.simulate_keystrokes("left left left ctrl-enter");
    assert_eq!(f.read_with(cx, |f, _| f.path()), Some(d.join("New one.md")));
    // another name goes into the links
    f.update_in(cx, |f, w, cx| {
        f.show_note(d.join("Whale.md"), None, w, cx);
        f.rename("Blue whale", cx)
    });
    assert!(get("Boat.md").starts_with("from a [[Blue whale]]"));
    assert!(get("Boat.md").contains("see [[Blue whale]] and"));
    // the graph, and a step out of it
    cx.simulate_keystrokes("ctrl-g");
    until(cx, &f, "the graph", |f| {
        f.graph.nodes.len() == 3 && !f.graph.moves()
    });
    wait(cx, 40);
    let p = f.read_with(cx, |f, _| f.graph.seen("Boat")).unwrap();
    cx.simulate_click(p, Modifiers::default());
    assert_eq!(
        f.read_with(cx, |f, _| (f.path(), f.view)),
        (Some(d.join("Boat.md")), View::Note)
    );
    // a command of a plugin by its name
    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input("gather");
    cx.simulate_keystrokes("enter");
    until(cx, &f, "the list of tasks", |f| {
        f.path().is_some_and(|p| p.ends_with("To do.md"))
    });
    assert_eq!(get("To do.md"), "# To do\n\n## [[Boat]]\n\n- paint\n");
    // versions without a server
    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input("machines");
    cx.simulate_keystrokes("enter");
    wait(cx, 40);
    press(cx, "begin");
    until(cx, &f, "a version", |f| {
        f.step.state.last.is_some() && !f.step.busy
    });
    f.update_in(cx, |f, w, cx| f.show_note(d.join("Boat.md"), None, w, cx));
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("all gone");
    until(cx, &f, "written again", |f| f.quiet());
    f.update_in(cx, |f, w, cx| {
        f.sync(false, false, cx);
        f.look_at(View::Versions, w, cx)
    });
    until(cx, &f, "the versions", |f| {
        !f.versions.is_empty() && f.version.is_some()
    });
    let last = f.read_with(cx, |f, _| f.versions.len() - 1);
    f.update_in(cx, |f, _, cx| f.show_version(last, cx));
    until(cx, &f, "the old one", |f| {
        f.version.as_ref().is_some_and(|v| v.0 == last)
    });
    press(cx, "restore");
    until(cx, &f, "it is back", |f| f.quiet());
    let now = get("Boat.md");
    assert!(now.starts_with("from a [[Blue whale]]"), "{now:?}");
    // every page can be drawn
    for v in [View::Plugins, View::Sync, View::Graph, View::Note] {
        f.update_in(cx, |f, w, cx| f.look_at(v, w, cx));
        wait(cx, 40);
    }
}
