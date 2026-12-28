//! walks through the window as a hand would
use core::prelude::v1::test;
use std::time::Duration;

use coral::testing::{press, tree, until, wait, window};
use gpui::*;

#[gpui::test]
fn camera(cx: &mut TestAppContext) {
    use crate::camera::Camera;
    let d = tree("camera");
    std::fs::create_dir_all(d.join("conf")).unwrap();
    std::fs::write(
        d.join("conf/user-dirs.dirs"),
        format!(
            "XDG_PICTURES_DIR=\"{0}/p\"\nXDG_VIDEOS_DIR=\"{0}/v\"\n",
            d.display()
        ),
    )
    .unwrap();
    // SAFETY: the other tests don't read these
    unsafe {
        std::env::set_var("REEF_CAMERA", "testsrc2=s=640x480:r=30");
        std::env::set_var("XDG_CONFIG_HOME", d.join("conf"))
    };
    let (f, cx) = window(cx, Camera::new);
    until(cx, &f, "a picture", |f| f.state().0);
    wait(cx, 60);
    press(cx, "shoot");
    until(cx, &f, "it is kept", |f| f.state().1.is_some());
    let p = f.read_with(cx, |f, _| f.state().1).unwrap();
    assert!(
        p.starts_with(d.join("p/Camera")) && image::image_dimensions(&p).unwrap() == (1280, 720)
    );
    press(cx, "kind-1");
    press(cx, "shoot");
    assert!(f.read_with(cx, |f, _| f.state().2));
    for _ in 0..120 {
        cx.executor().advance_clock(Duration::from_millis(100));
        wait(cx, 24)
    }
    press(cx, "shoot");
    let v = f.read_with(cx, |f, _| f.state().1).unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    let o = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(&v)
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&o.stdout)
            .trim()
            .parse::<f32>()
            .unwrap_or(0.)
            > 0.5,
        "{v:?} {}",
        String::from_utf8_lossy(&o.stderr)
    );
}
