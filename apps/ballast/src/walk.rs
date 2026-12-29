//! walks through the window as a hand would
use core::prelude::v1::test;

use coral::testing::{press, tree, until, wait, window};
use gpui::*;

#[gpui::test]
fn disks(cx: &mut TestAppContext) {
    use crate::disks::Disks;
    let d = tree("disks");
    for (p, n) in [
        ("big/a.bin", 6),
        ("big/deep/b.bin", 3),
        ("small/c.bin", 2),
        ("code/target/x.bin", 24),
    ] {
        let p = d.join(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, vec![1u8; n << 20]).unwrap()
    }
    std::fs::write(d.join("code/Cargo.toml"), "x").unwrap();
    std::fs::hard_link(d.join("big/a.bin"), d.join("big/deep/again.bin")).unwrap();
    let p = d.clone();
    let (f, cx) = window(cx, |w, cx| Disks::new(Some(p), w, cx));
    until(cx, &f, "the sizes", |f| f.known().is_some());
    let mb = f.read_with(cx, |f, _| f.known().unwrap() >> 20);
    assert!((35..37).contains(&mb), "{mb}");
    let first = cx.debug_bounds("tab-0").unwrap();
    let last = cx.debug_bounds("tab-3").unwrap();
    let center = (f32::from(first.left()) + f32::from(last.right())) / 2.;
    assert!((center - 550.).abs() <= 1., "tab center: {center}");
    // code is the largest, big the second
    press(cx, "size-1");
    assert_eq!(f.read_with(cx, |f, _| f.where_now()), d.join("big"));
    cx.simulate_keystrokes("backspace");
    wait(cx, 60);
    let q = d.join("big");
    f.update(cx, |f, cx| f.throw_for_test(q, cx));
    until(cx, &f, "it is gone", |f| f.known().unwrap() >> 20 < 28);
    assert!(!d.join("big").exists());
    for t in ["tab-1", "tab-2", "tab-3", "tab-0"] {
        press(cx, t)
    }
    // formatting: the disks here are invented, and the order goes nowhere without the name typed by hand
    let v = serde_json::json!({ "formats": ["ext4", "exfat"], "disks": [{ "path": "/dev/none9", "name": "Stick", "serial": "1", "size": 8000000000u64, "out": true, "no": "", "parts": [
        { "path": "/dev/none9p1", "name": "PHOTOS", "type": "vfat", "size": 7000000000u64, "at": "", "no": "" }, { "path": "/dev/none9p2", "name": "system", "type": "btrfs", "size": 5, "at": "/", "own": true, "no": "the system lives there" }] }] });
    f.update(cx, |f, cx| {
        f.disks_for_test(v);
        cx.notify()
    });
    wait(cx, 60);
    assert!(
        cx.debug_bounds("format-/dev/none9p2").is_none()
            && cx.debug_bounds("whole-/dev/none9").is_some()
    );
    press(cx, "format-/dev/none9p1");
    let (ready, kind, title) = f.read_with(cx, |f, cx| f.form_for_test(cx)).unwrap();
    assert!(
        !ready && kind == "exfat" && title.contains("none9p1") && title.contains("GB"),
        "{title}"
    );
    press(cx, "fs-ext4");
    cx.simulate_input("films");
    cx.simulate_keystrokes("enter enter enter");
    press(cx, "format-yes");
    cx.simulate_input("none9p");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        f.read_with(cx, |f, cx| (
            f.busy_for_test(),
            f.form_for_test(cx).map(|x| (x.0, x.1))
        )),
        (None, Some((false, "ext4".into())))
    );
    cx.simulate_input("1");
    assert!(f.read_with(cx, |f, cx| f.form_for_test(cx).unwrap().0));
    cx.simulate_keystrokes("escape");
    wait(cx, 60);
    assert!(f.read_with(cx, |f, cx| f.form_for_test(cx).is_none()
        && f.busy_for_test().is_none()));
}

/// a real format, all the way: `sudo losetup -fP --show FILE`, then REEF_STORAGE_ONLY=/dev/loopN
#[gpui::test]
#[ignore]
fn format_a_loop_device(cx: &mut TestAppContext) {
    use crate::disks::Disks;
    let dev = std::env::var("REEF_STORAGE_ONLY").unwrap();
    assert!(dev.starts_with("/dev/loop"));
    let d = tree("format");
    let (f, cx) = window(cx, |w, cx| Disks::new(Some(d), w, cx));
    press(cx, "tab-2");
    until(cx, &f, "the device", |f| {
        f.got_for_test()["disks"][0]["path"] == dev.as_str()
    });
    wait(cx, 60);
    press(cx, Box::leak(format!("format-{dev}p1").into_boxed_str()));
    press(cx, "fs-btrfs");
    cx.simulate_input("films");
    cx.simulate_keystrokes("enter");
    cx.simulate_input(&format!("{}p1", dev.trim_start_matches("/dev/")));
    wait(cx, 60);
    press(cx, "format-yes");
    until(cx, &f, "the new disk", |f| {
        let g = f.got_for_test();
        let p = &g["disks"][0]["parts"][0];
        p["type"] == "btrfs" && p["name"] == "films"
    });
}
