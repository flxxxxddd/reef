//! a hand that walks through the window, over real films and songs that ffmpeg makes for it
use core::prelude::v1::test;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use coral::{motion, theme::Theme};
use gpui::*;

use crate::window::{Memory, Player, colour};

fn wait(cx: &mut VisualTestContext, ms: u64) {
    for _ in 0..ms / 12 {
        std::thread::sleep(Duration::from_millis(12));
        cx.executor().advance_clock(Duration::from_millis(12));
        cx.run_until_parked();
    }
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}
fn until(cx: &mut VisualTestContext, f: &Entity<Player>, what: &str, ok: impl Fn(&Player) -> bool) {
    for _ in 0..80 {
        if f.read_with(cx, |f, _| ok(f)) {
            return;
        }
        wait(cx, 60)
    }
    panic!("it never came: {what}");
}
fn press(cx: &mut VisualTestContext, name: &'static str) {
    let b = cx.debug_bounds(name).unwrap_or_else(|| panic!("no {name}"));
    cx.simulate_click(b.center(), Modifiers::default());
    wait(cx, 120);
}

fn made(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("player-walk-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&d).ok();
    std::fs::create_dir_all(&d).unwrap();
    let ff = |a: &[&str], out: &str| {
        assert!(
            Command::new("ffmpeg")
                .args(["-v", "error", "-y"])
                .args(a)
                .arg(d.join(out))
                .status()
                .unwrap()
                .success()
        )
    };
    for i in [1, 2, 10] {
        ff(
            &[
                "-f",
                "lavfi",
                "-i",
                "sine=440:d=20",
                "-metadata",
                &format!("title=song {i}"),
                "-metadata",
                "artist=nobody",
            ],
            &format!("s{i}.flac"),
        )
    }
    ff(
        &[
            "-f",
            "lavfi",
            "-i",
            "color=red:s=320x180:r=25:d=20",
            "-f",
            "lavfi",
            "-i",
            "sine=300:d=20",
            "-c:v",
            "png",
            "-c:a",
            "flac",
        ],
        "film.mkv",
    );
    std::fs::write(
        d.join("film.srt"),
        "1\n00:00:00,000 --> 00:00:19,000\nhello\n",
    )
    .unwrap();
    d
}

fn window<'a>(
    d: &std::path::Path,
    file: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Player>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        cx.set_global(Theme::load());
        motion::wear(motion::Style {
            motion: 0,
            ..Default::default()
        })
    });
    let p = d.join(file).display().to_string();
    let (f, cx) =
        cx.add_window_view(|w, cx| Player::new(vec![p], Memory::default(), None, None, w, cx));
    cx.simulate_resize(size(px(1000.), px(680.)));
    (f, cx)
}

#[gpui::test]
fn songs(cx: &mut TestAppContext) {
    let d = made("songs");
    let (f, cx) = window(&d, "s2.flac", cx);
    until(cx, &f, "the song", |f| {
        f.title() == "song 2" && f.secs > 19. && f.time > 0.1
    });
    until(cx, &f, "its waves and its neighbours", |f| {
        f.waves.is_some() && f.songs.values().filter(|s| s.secs > 19.).count() == 3
    });
    assert!(f.read_with(cx, |f, _| f.queue.len() == 3
        && f.pos == Some(1)
        && !f.film()
        && f.artist() == "nobody"));
    wait(cx, 120);
    press(cx, "play");
    until(cx, &f, "a pause", |f| f.paused);
    press(cx, "next");
    until(cx, &f, "the last song", |f| {
        f.title() == "song 10" && !f.paused && !f.has_next()
    });
    press(cx, "seek");
    until(cx, &f, "the middle", |f| f.time > 9. && f.time < 13.);
    press(cx, "volume");
    until(cx, &f, "half as loud", |f| (f.volume - 50.).abs() < 3.);
    // back: to the beginning first, then to the one before
    press(cx, "prev");
    until(cx, &f, "the beginning", |f| {
        f.time < 3. && f.title() == "song 10"
    });
    press(cx, "prev");
    until(cx, &f, "the song before", |f| f.title() == "song 2");
    press(cx, "repeat");
    press(cx, "shuffle");
    press(cx, "more");
    assert!(f.read_with(cx, |f, _| f.menu.is_some()
        && f.shuffle
        && f.mem.repeat == 1));
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("]");
    until(cx, &f, "faster", |f| f.speed == 1.25);
    std::fs::remove_dir_all(d).ok();
}

#[gpui::test]
fn a_film(cx: &mut TestAppContext) {
    let d = made("film");
    let (f, cx) = window(&d, "film.mkv", cx);
    until(cx, &f, "a frame", |f| {
        f.film() && f.frame.is_some() && f.shape == (320., 180.)
    });
    wait(cx, 400);
    // red and whole, as large as it is seen
    let (s, p) = f.read_with(cx, |f, _| {
        let i = f.frame.clone().unwrap();
        let s = i.size(0);
        (s, i.as_bytes(0).unwrap()[..4].to_vec())
    });
    assert!(
        s.width.0 > 640 && (s.width.0 as f32 / s.height.0 as f32 - 16. / 9.).abs() < 0.02,
        "{s:?}"
    );
    assert!(p[2] > 200 && p[0] < 60 && p[3] == 255, "{p:?}");
    // only the film is in the list, the subtitles beside it are found
    assert!(f.read_with(cx, |f, _| f.queue.len() == 1
        && f.tracks.iter().any(|t| t.kind == "sub")));
    press(cx, "stage");
    until(cx, &f, "a pause", |f| f.paused);
    // the pointer over the line shows that place
    let b = cx.debug_bounds("seek").unwrap();
    cx.simulate_mouse_move(b.center(), None, Modifiers::default());
    until(cx, &f, "a look at the middle", |f| {
        f.peek.made.values().any(Option::is_some)
    });
    cx.simulate_keystrokes("space");
    until(cx, &f, "it plays", |f| !f.paused);
    cx.simulate_mouse_move(point(px(500.), px(200.)), None, Modifiers::default());
    wait(cx, 60);
    f.update(cx, |f, _| f.over = false);
    until(cx, &f, "the bars go away", |f| !f.shown);
    std::fs::write(d.join("film.txt"), "x").unwrap();
    std::fs::remove_dir_all(d).ok();
}

#[test]
fn colours() {
    let px = |c: [u8; 4], n| c.repeat(n);
    let c =
        colour(&[px([200, 40, 20, 255], 3000), px([128, 128, 128, 255], 9000)].concat()).unwrap();
    assert!((c.h * 360. - 227.).abs() < 12., "{c:?}");
    assert!(colour(&px([90, 90, 90, 255], 5000)).is_none());
}
