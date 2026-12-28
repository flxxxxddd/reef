//! camera: what it sees, pictures and films of it. ffmpeg reads the device
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use coral::kit::*;
use coral::menu::MenuItem;
use coral::model::{Entry, home};
use coral::motion::{glide, glide_from, key, squeeze, turn, warm};
use coral::thumbs::Thumbs;
use coral::win::*;
use coral::{store, trash};
use gpui::prelude::*;
use gpui::*;

const W: u32 = 1280;
const H: u32 = 720;

#[derive(Clone, Debug, PartialEq)]
pub struct Cam {
    pub path: String,
    pub name: String,
}

pub fn cams() -> Vec<Cam> {
    if let Some(v) = std::env::var_os("REEF_CAMERA") {
        return vec![Cam {
            path: v.to_string_lossy().into_owned(),
            name: "a test".into(),
        }];
    }
    let mut v: Vec<(u32, Cam)> = std::fs::read_dir("/sys/class/video4linux")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            // a camera has more than one device; the first gives pictures
            if std::fs::read_to_string(e.path().join("index")).is_ok_and(|i| i.trim() != "0") {
                return None;
            }
            Some((
                n.strip_prefix("video")?.parse().ok()?,
                Cam {
                    path: format!("/dev/{n}"),
                    name: std::fs::read_to_string(e.path().join("name"))
                        .unwrap_or(n)
                        .trim()
                        .split(':')
                        .next()
                        .unwrap_or("camera")
                        .to_string(),
                },
            ))
        })
        .collect();
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|x| x.1).collect()
}

/// the words for ffmpeg; `film`: written there too
fn words(c: &Cam, plain: bool, film: Option<&PathBuf>) -> Vec<String> {
    let mut a: Vec<String> = ["-v", "error", "-y"].map(String::from).into();
    let test = c.path.starts_with("testsrc");
    if test {
        a.extend(["-re", "-f", "lavfi", "-i", &c.path].map(String::from))
    } else {
        a.extend(["-f", "v4l2", "-thread_queue_size", "64"].map(String::from));
        // cameras are quick only when they press the pictures themselves
        if !plain {
            a.extend(
                [
                    "-input_format",
                    "mjpeg",
                    "-video_size",
                    "1280x720",
                    "-framerate",
                    "30",
                ]
                .map(String::from),
            )
        }
        a.extend(["-i".into(), c.path.clone()]);
    }
    if film.is_some() && !test {
        a.extend(["-f", "pulse", "-thread_queue_size", "512", "-i", "default"].map(String::from))
    }
    a.extend([
        "-map".into(),
        "0:v".into(),
        "-vf".into(),
        format!("scale={W}:{H}:force_original_aspect_ratio=decrease,pad={W}:{H}:-1:-1"),
        "-pix_fmt".into(),
        "bgra".into(),
        "-f".into(),
        "rawvideo".into(),
        "pipe:1".into(),
    ]);
    if let Some(f) = film {
        a.extend(["-map", "0:v"].map(String::from));
        if !test {
            a.extend(["-map", "1:a", "-c:a", "aac", "-b:a", "160k"].map(String::from))
        }
        a.extend(
            [
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "21",
                "-pix_fmt",
                "yuv420p",
                "-movflags",
                "+faststart",
            ]
            .map(String::from),
        );
        a.push(f.display().to_string())
    }
    a
}

struct Eye {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: async_channel::Receiver<Vec<u8>>,
}
impl Eye {
    fn open(c: &Cam, plain: bool, film: Option<&PathBuf>) -> Result<Eye, String> {
        let mut p = Command::new("ffmpeg")
            .args(words(c, plain, film))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("ffmpeg: {e}"))?;
        let (tx, rx) = async_channel::bounded(1);
        let mut o = p.stdout.take().unwrap();
        std::thread::spawn(move || {
            loop {
                let mut b = vec![0u8; (W * H * 4) as usize];
                if o.read_exact(&mut b).is_err() {
                    return;
                }
                if tx.is_closed() {
                    return;
                }
                tx.force_send(b).ok();
            }
        });
        Ok(Eye {
            stdin: p.stdin.take(),
            child: p,
            rx,
        })
    }
    /// a film has to be closed by ffmpeg itself
    fn end(mut self) {
        std::thread::spawn(move || {
            if let Some(mut i) = self.stdin.take() {
                i.write_all(b"q").ok();
            }
            while self.rx.recv_blocking().is_ok() {}
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(8) {
                if matches!(self.child.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(40))
            }
            self.child.kill().ok();
            self.child.wait().ok();
        });
    }
}

pub struct Camera {
    core: Core<Camera>,
    cams: Vec<Cam>,
    at: usize,
    eye: Option<Eye>,
    turn: u64,
    frame: Option<Arc<RenderImage>>,
    raw: Option<Vec<u8>>,
    plain: bool,
    mirror: bool,
    film: bool,
    wait: u8,
    count: Option<u8>,
    since: Option<(Instant, PathBuf)>,
    flash: u64,
    last: Option<PathBuf>,
}

impl Win for Camera {
    const TITLE: &'static str = "periscope";
    const ICON: &'static str = "camera";
    fn core(&mut self) -> &mut Core<Self> {
        &mut self.core
    }
    fn may_close(&mut self, _: &mut Window, _: &mut Context<Self>) -> bool {
        if let Some(e) = self.eye.take() {
            e.end()
        }
        true
    }
    fn key(
        &mut self,
        k: &str,
        _: Modifiers,
        _: bool,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match k {
            "space" | "enter" => self.shoot(cx),
            "m" => self.mirror = !self.mirror,
            "v" | "tab" if self.since.is_none() => self.film = !self.film,
            "t" => {
                self.wait = match self.wait {
                    0 => 3,
                    3 => 10,
                    _ => 0,
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }
}

impl Camera {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Camera {
        let mut s = Camera {
            core: Core::new(window, cx),
            cams: cams(),
            at: 0,
            eye: None,
            turn: 0,
            frame: None,
            raw: None,
            plain: false,
            mirror: true,
            film: false,
            wait: 0,
            count: None,
            since: None,
            flash: 0,
            last: None,
        };
        s.look(None, cx);
        // a camera that is plugged in later
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                if this
                    .update(cx, |s, cx| {
                        let v = cams();
                        if v != s.cams {
                            s.cams = v;
                            s.at = s.at.min(s.cams.len().saturating_sub(1));
                            if s.eye.is_none() {
                                s.look(None, cx)
                            }
                            cx.notify()
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        s
    }

    fn look(&mut self, film: Option<PathBuf>, cx: &mut Context<Self>) {
        if let Some(e) = self.eye.take() {
            e.end()
        }
        self.turn += 1;
        let (t, plain) = (self.turn, self.plain);
        let Some(c) = self.cams.get(self.at).cloned() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            // the device is free a moment after the last one is gone
            cx.background_executor()
                .timer(Duration::from_millis(if t > 1 { 700 } else { 1 }))
                .await;
            let rx = this
                .update(cx, |s, cx| {
                    if s.turn != t {
                        return None;
                    }
                    match Eye::open(&c, plain, film.as_ref()) {
                        Ok(e) => {
                            let r = e.rx.clone();
                            s.eye = Some(e);
                            Some(r)
                        }
                        Err(e) => {
                            s.wrong(e, cx);
                            None
                        }
                    }
                })
                .ok()
                .flatten();
            let Some(rx) = rx else { return };
            let mut n = 0u32;
            while let Ok(b) = rx.recv().await {
                n += 1;
                let Some(i) = image::RgbaImage::from_raw(W, H, b.clone()) else {
                    continue;
                };
                let i = Arc::new(RenderImage::new(vec![image::Frame::new(i)]));
                if !this
                    .update(cx, |s, cx| {
                        if s.turn != t {
                            return false;
                        }
                        s.raw = Some(b);
                        if let Some(o) = s.frame.replace(i) {
                            cx.drop_image(o, None)
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false)
                {
                    return;
                }
            }
            this.update(cx, |s, cx| {
                if s.turn == t {
                    s.eye = None;
                    if n == 0 && !s.plain && !s.cams.is_empty() {
                        s.plain = true;
                        s.look(None, cx)
                    } else {
                        if s.since.take().is_some() {
                            s.wrong("the film has stopped by itself", cx)
                        }
                        s.frame = None;
                        s.raw = None
                    }
                    cx.notify()
                }
            })
            .ok();
        })
        .detach();
    }

    fn folder(&self, film: bool) -> PathBuf {
        let d = store::user_dir(if film { "VIDEOS" } else { "PICTURES" })
            .unwrap_or_else(home)
            .join("Camera");
        std::fs::create_dir_all(&d).ok();
        d
    }
    fn name(&self, film: bool, e: &str) -> PathBuf {
        trash::free(&self.folder(film).join(format!(
            "{}.{e}",
            jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H-%M-%S")
        )))
    }

    fn shoot(&mut self, cx: &mut Context<Self>) {
        if let Some((_, p)) = self.since.take() {
            self.last = Some(p);
            self.look(None, cx);
            self.say("the film is in the videos", "check", cx);
            return;
        }
        if self.raw.is_none() || self.count.is_some() {
            return;
        }
        if self.wait == 0 {
            self.now(cx);
            return;
        }
        self.count = Some(self.wait);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let more = this.update(cx, |s, cx| {
                    cx.notify();
                    match s.count {
                        Some(n) if n > 1 => {
                            s.count = Some(n - 1);
                            true
                        }
                        Some(_) => {
                            s.count = None;
                            s.now(cx);
                            false
                        }
                        None => false,
                    }
                });
                if !more.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    fn now(&mut self, cx: &mut Context<Self>) {
        if self.film {
            let p = self.name(true, "mp4");
            self.since = Some((Instant::now(), p.clone()));
            self.look(Some(p), cx);
            return;
        }
        let Some(mut b) = self.raw.clone() else {
            return;
        };
        self.flash += 1;
        let (p, mirror) = (self.name(false, "jpg"), self.mirror);
        if !cfg!(test) {
            std::thread::spawn(|| {
                coral::desktop::sound(
                    "/usr/share/sounds/freedesktop/stereo/camera-shutter.oga",
                    1.,
                )
            });
        }
        later(
            cx,
            move || {
                for x in b.as_chunks_mut::<4>().0 {
                    x.swap(0, 2)
                }
                let i = image::DynamicImage::from(
                    image::RgbaImage::from_raw(W, H, b).ok_or("no picture")?,
                );
                let i = if mirror { i.fliph() } else { i };
                let f = std::fs::File::create(&p).map_err(|e| e.to_string())?;
                i.to_rgb8()
                    .write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(
                        std::io::BufWriter::new(f),
                        94,
                    ))
                    .map_err(|e| e.to_string())?;
                Ok::<_, String>(p)
            },
            |s, r, cx| match r {
                Ok(p) => s.last = Some(p),
                Err(e) => s.wrong(e, cx),
            },
        );
    }
}

impl Render for Camera {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = begin(self, window, cx);
        let (ww, wh) = (
            f32::from(window.viewport_size().width) - 28.,
            f32::from(window.viewport_size().height) - 52. - 112.,
        );
        let k = (ww / W as f32).min(wh / H as f32).max(0.05);
        let (w, h) = (W as f32 * k, H as f32 * k);
        let mirror = turn(key("mirror"), self.mirror, 300., 0.);
        let light = 1.
            - glide_from(
                key(("flash", self.flash)),
                if self.flash > 0 { 0. } else { 1. },
                1.,
                420.,
                0.,
            );
        let film = self.since.is_some();
        let see: AnyElement = match self.frame.clone() {
            Some(i) => {
                // the picture is drawn in thin strips from the other side: there is no mirror for whole ones
                let m = mirror > 0.5;
                div()
                    .relative()
                    .w(px(w))
                    .h(px(h))
                    .rounded(px(20.))
                    .overflow_hidden()
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |b, _, w, _| {
                                if !m {
                                    w.paint_image(b, b, Corners::all(px(20.)), i.clone(), 0, false)
                                        .ok();
                                    return;
                                }
                                let n = 160;
                                let s = b.size.width / n as f32;
                                for j in 0..n {
                                    let to = Bounds::new(
                                        b.origin + point(s * j as f32, px(0.)),
                                        size(s + px(0.6), b.size.height),
                                    );
                                    let from = Bounds::new(
                                        point(to.origin.x - s * (n - 1 - j) as f32, b.origin.y),
                                        b.size,
                                    );
                                    w.paint_image(
                                        to,
                                        from,
                                        Corners::default(),
                                        i.clone(),
                                        0,
                                        false,
                                    )
                                    .ok();
                                }
                            },
                        )
                        .size_full(),
                    )
                    .when(light > 0.01, |d| {
                        d.child(div().absolute().size_full().bg(white().alpha(light)))
                    })
                    .children(self.count.map(|n| {
                        div()
                            .absolute()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .text_size(px(
                                        120. * glide_from(key(("count", n)), 1.5, 1., 420., 1.5)
                                    ))
                                    .line_height(px(150.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(white())
                                    .child(n.to_string()),
                            )
                    }))
                    .children(self.since.as_ref().map(|s| {
                        div().absolute().top(px(14.)).left(px(14.)).child(
                            div()
                                .px(px(11.))
                                .h(px(28.))
                                .rounded_full()
                                .bg(black().alpha(0.55))
                                .text_color(white())
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(div().size(px(9.)).rounded_full().bg(t.danger))
                                .child(coral::text::hms(s.0.elapsed().as_secs() as i64)),
                        )
                    }))
                    .into_any_element()
            }
            None => div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .size(px(92.))
                        .rounded_full()
                        .bg(t.accent.alpha(0.1))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon("camera", 40., t.accent)),
                )
                .child(bold(
                    if self.cams.is_empty() {
                        "no camera is connected"
                    } else {
                        "waking it up…"
                    },
                    15.,
                ))
                .when(self.cams.is_empty(), |d| {
                    d.child(soft("plug one in, it is found by itself", &t))
                })
                .into_any_element(),
        };
        let thumb = self
            .last
            .as_ref()
            .and_then(|p| Entry::read(p))
            .and_then(|e| Thumbs::get(&e, false, cx));
        let id = ElementId::from("shoot");
        let kk = key(&id);
        let square = glide(key("square"), if film { 1. } else { 0. }, 320., 1.4);
        let s = squeeze(kk).clamp(0.8, 1.05);
        let core = 54. * s * (1. - 0.44 * square);
        let ready = self.frame.is_some();
        let low = div()
            .flex_none()
            .h(px(112.))
            .w_full()
            .px(px(26.))
            .flex()
            .items_center()
            .child(div().flex_1().flex().items_center().gap(px(10.)).children(
                self.last.clone().map(|p| {
                    div()
                        .id("last")
                        .size(px(58.))
                        .rounded(px(15.))
                        .overflow_hidden()
                        .bg(t.card)
                        .border_1()
                        .border_color(t.line)
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .map(|d| match thumb {
                            Some(i) => d.child(
                                img(i)
                                    .size_full()
                                    .object_fit(ObjectFit::Cover)
                                    .rounded(px(15.)),
                            ),
                            None => d.child(icon("photo", 20., t.muted)),
                        })
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if let Err(e) = start("xdg-open", &[&p.display().to_string()]) {
                                s.wrong(e, cx)
                            }
                        }))
                }),
            ))
            .child(
                lively(div().id(id).debug_selector(|| "shoot".into()), kk)
                    .size(px(74.))
                    .flex_none()
                    .rounded_full()
                    .border_4()
                    .border_color(t.fg.alpha(0.75 + 0.25 * warm(kk)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .when(!ready, |d| d.opacity(0.35))
                    .child(
                        div()
                            .size(px(core.max(4.)))
                            .rounded(px(core / 2. * (1. - 0.62 * square.clamp(0., 1.))))
                            .bg(if self.film { t.danger } else { t.accent }),
                    )
                    .on_click(cx.listener(|s, _, _, cx| s.shoot(cx))),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .justify_end()
                    .gap(px(4.))
                    .child(round("wait", "hourglass", 38., self.wait > 0, &t).on_click(
                        cx.listener(|s, _, _, cx| {
                            s.wait = match s.wait {
                                0 => 3,
                                3 => 10,
                                _ => 0,
                            };
                            let n = s.wait;
                            s.say(
                                if n > 0 {
                                    format!("after {n} seconds")
                                } else {
                                    "at once".into()
                                },
                                "hourglass",
                                cx,
                            )
                        }),
                    ))
                    .child(
                        round("mirror", "flip-vertical", 38., self.mirror, &t).on_click(
                            cx.listener(|s, _, _, cx| {
                                s.mirror = !s.mirror;
                                cx.notify()
                            }),
                        ),
                    )
                    .when(self.cams.len() > 1, |d| {
                        d.child(round("which", "camera-rotate", 38., false, &t).on_click(
                            cx.listener(|s, e: &ClickEvent, w, cx| {
                                if s.since.is_none() {
                                    let m = s
                                        .cams
                                        .iter()
                                        .enumerate()
                                        .map(|(i, c)| {
                                            MenuItem::check(
                                                c.name.clone(),
                                                "camera",
                                                s.at == i,
                                                move |s: &mut Self, _, cx| {
                                                    s.at = i;
                                                    s.plain = false;
                                                    s.look(None, cx)
                                                },
                                            )
                                        })
                                        .collect();
                                    s.popup(e.position(), m, w, cx)
                                }
                            }),
                        ))
                    }),
            );
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(see),
            )
            .child(low);
        let head = vec![
            space(),
            tabs(
                "kind",
                &["picture", "film"],
                self.film as usize,
                80.,
                &t,
                cx,
                |s, i, _, _| {
                    if s.since.is_none() {
                        s.film = i == 1
                    }
                },
            )
            .into_any_element(),
            space(),
        ];
        frame(self, Self::TITLE, head, body, window, &t, cx)
    }
}

#[cfg(test)]
impl Camera {
    pub fn state(&self) -> (bool, Option<PathBuf>, bool) {
        (
            self.frame.is_some(),
            self.last.clone(),
            self.since.is_some(),
        )
    }
}
