//! clock: cities, alarms, a timer and a stopwatch. What has to ring is kept by systemd, so the window may be closed
use std::path::PathBuf;
use std::process::Child;
use std::time::{Duration, Instant};

use coral::input::{Input, InputEvent};
use coral::kit::*;
use coral::motion::{glide, key};
use coral::text::hms;
use coral::theme::Theme;
use coral::win::*;
use coral::{motion, store};
use gpui::prelude::*;
use gpui::*;
use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Alarm {
    pub id: u64,
    pub hour: i8,
    pub minute: i8,
    pub days: [bool; 7],
    pub name: String,
    pub on: bool,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub cities: Vec<String>,
    pub alarms: Vec<Alarm>,
    pub total: i64,
    pub left: Option<i64>,
    pub ends: Option<i64>,
}

fn kept_file() -> PathBuf {
    store::state_dir("tide").join("clock.json")
}
fn units() -> PathBuf {
    store::config_home().join("systemd/user")
}
const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// the timer of systemd for an alarm
pub fn unit(a: &Alarm) -> String {
    let days: Vec<&str> = DAYS
        .iter()
        .zip(a.days)
        .filter(|d| d.1)
        .map(|d| *d.0)
        .collect();
    let d = if days.is_empty() {
        String::new()
    } else {
        format!("{} ", days.join(","))
    };
    format!(
        "[Unit]\nDescription=Alarm of the clock\n\n[Timer]\nOnCalendar={d}*-*-* {:02}:{:02}:00\nAccuracySec=1s\nUnit=reef-alarm-{}.service\n\n[Install]\nWantedBy=timers.target\n",
        a.hour, a.minute, a.id
    )
}

fn arrange(a: &Alarm) -> Result<(), String> {
    if cfg!(test) {
        return Ok(());
    }
    let (d, n) = (units(), format!("reef-alarm-{}", a.id));
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let t = format!("{n}.timer");
    if a.on {
        std::fs::write(
            d.join(format!("{n}.service")),
            format!(
                "[Unit]\nDescription=Alarm of the clock\n\n[Service]\nExecStart=\"{}\" ring {}\n",
                me(),
                a.id
            ),
        )
        .map_err(|e| e.to_string())?;
        std::fs::write(d.join(&t), unit(a)).map_err(|e| e.to_string())?;
        told_by("systemctl", &["--user", "daemon-reload"], "")?;
        told_by("systemctl", &["--user", "enable", &t], "")?;
        told_by("systemctl", &["--user", "restart", &t], "")?;
    } else if d.join(&t).exists() {
        told_by("systemctl", &["--user", "disable", "--now", &t], "")?;
        std::fs::remove_file(d.join(&t)).ok();
        std::fs::remove_file(d.join(format!("{n}.service"))).ok();
        told_by("systemctl", &["--user", "daemon-reload"], "")?;
    }
    Ok(())
}

/// this program, as systemd has to call it later
fn me() -> String {
    std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or("reef-tide".into())
}

/// The alarms of the older name were copied with everything else, but systemd still holds them under that name: they come
/// over to ours, so that each rings once
pub fn take_over() {
    let kept: Kept = store::read(&kept_file());
    for a in kept.alarms.iter().filter(|a| a.on) {
        if let Err(e) = arrange(a) {
            eprintln!("alarm {}: {e}", a.id);
            continue;
        }
        let old = format!("shell-alarm-{}", a.id);
        if !units().join(format!("{old}.timer")).exists() {
            continue;
        }
        told_by(
            "systemctl",
            &["--user", "disable", "--now", &format!("{old}.timer")],
            "",
        )
        .ok();
        for x in ["timer", "service"] {
            std::fs::remove_file(units().join(format!("{old}.{x}"))).ok();
        }
        told_by("systemctl", &["--user", "daemon-reload"], "").ok();
    }
}

fn later_ring(unit: &str, secs: i64, what: &str) -> Result<(), String> {
    if cfg!(test) {
        return Ok(());
    }
    hush(unit);
    told_by(
        "systemd-run",
        &[
            "--user",
            "--quiet",
            "--collect",
            &format!("--unit={unit}"),
            &format!("--on-active={}", secs.max(1)),
            "--timer-property=AccuracySec=100ms",
            "--",
            &me(),
            "ring",
            what,
        ],
        "",
    )
    .map(|_| ())
}
fn hush(unit: &str) {
    if !cfg!(test) {
        told_by(
            "systemctl",
            &["--user", "stop", &format!("{unit}.timer")],
            "",
        )
        .ok();
    }
}

/// hours and minutes until it rings
pub fn until(a: &Alarm, now: &ZonedDateTime) -> Option<i64> {
    let at = a.hour as i64 * 60 + a.minute as i64;
    let have = now.hour() as i64 * 60 + now.minute() as i64;
    let day = now.weekday().to_monday_zero_offset() as usize;
    let any = !a.days.contains(&true);
    (0..=7)
        .filter(|d| any || a.days[(day + *d as usize) % 7])
        .map(|d| d * 1440 + at - have)
        .find(|m| *m > 0)
}

fn span(m: i64) -> String {
    let (d, h, m) = (m / 1440, m / 60 % 24, m % 60);
    [(d, "d"), (h, "h"), (m, "min")]
        .iter()
        .filter(|x| x.0 > 0)
        .map(|x| format!("{} {}", x.0, x.1))
        .collect::<Vec<_>>()
        .join(" ")
}

pub struct Clock {
    core: Core<Clock>,
    tab: usize,
    kept: Kept,
    find: Entity<Input>,
    zones: Vec<String>,
    open: Option<u64>,
    since: Option<Instant>,
    ran: Duration,
    laps: Vec<Duration>,
    _subs: Vec<Subscription>,
}

impl Win for Clock {
    const TITLE: &'static str = "tide";
    const ICON: &'static str = "clock";
    fn core(&mut self) -> &mut Core<Self> {
        &mut self.core
    }
    fn key(
        &mut self,
        k: &str,
        _: Modifiers,
        typing: bool,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if typing {
            return false;
        }
        match (self.tab, k) {
            (_, "1" | "2" | "3" | "4") => self.tab = k.parse::<usize>().unwrap() - 1,
            (2, "space") => self.timer_go(cx),
            (3, "space") => self.watch_go(),
            (3, "l") => self.lap(),
            (3, "r") => {
                self.since = None;
                self.ran = Duration::ZERO;
                self.laps.clear()
            }
            _ => return false,
        }
        cx.notify();
        true
    }
}

impl Clock {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Clock {
        let mut kept: Kept = store::read(&kept_file());
        if !kept_file().exists() {
            kept.cities = [
                "Europe/Moscow",
                "Europe/London",
                "America/New_York",
                "Asia/Tokyo",
            ]
            .map(String::from)
            .into();
            kept.total = 300
        }
        if kept.ends.is_some_and(|e| e <= Timestamp::now().as_second()) {
            kept.ends = None
        }
        let find = cx.new(|cx| Input::new("", "add a city", window, cx));
        let sub = cx.subscribe_in(&find, window, |s, i, e, w, cx| match e {
            InputEvent::Submit => {
                let q = i.read(cx).text().to_string();
                if let Some(z) = s.zones_for(&q).first().cloned() {
                    s.city(z, cx)
                }
            }
            InputEvent::Cancel => {
                i.update(cx, |i, cx| i.set("", cx));
                let f = s.core.focus.clone();
                w.focus(&f, cx)
            }
            _ => cx.notify(),
        });
        // the second hand
        cx.spawn(async move |this, cx| {
            loop {
                let ms = this
                    .read_with(cx, |s, _| {
                        if s.tab == 3 && s.since.is_some() {
                            33
                        } else {
                            200
                        }
                    })
                    .unwrap_or(0);
                if ms == 0 {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(ms))
                    .await;
                if this
                    .update(cx, |s, cx| {
                        let now = Timestamp::now().as_second();
                        if s.kept.ends.is_some_and(|e| e <= now) {
                            s.kept.ends = None;
                            s.keep()
                        }
                        cx.notify()
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let zones = jiff::tz::db()
            .available()
            .map(|z| z.to_string())
            .filter(|z| {
                z.contains('/')
                    && !z.starts_with("Etc/")
                    && !z.starts_with("posix")
                    && !z.starts_with("right")
                    && !z.starts_with("SystemV")
            })
            .collect();
        Clock {
            core: Core::new(window, cx),
            tab: 0,
            kept,
            find,
            zones,
            open: None,
            since: None,
            ran: Duration::ZERO,
            laps: vec![],
            _subs: vec![sub],
        }
    }

    fn keep(&self) {
        store::write(&kept_file(), &self.kept)
    }
    fn zones_for(&self, q: &str) -> Vec<String> {
        let q = q.trim().to_lowercase().replace(' ', "_");
        if q.is_empty() {
            return vec![];
        }
        let mut v: Vec<&String> = self
            .zones
            .iter()
            .filter(|z| z.to_lowercase().contains(&q))
            .collect();
        v.sort_by_key(|z| {
            !z.rsplit('/')
                .next()
                .unwrap_or("")
                .to_lowercase()
                .starts_with(&q)
        });
        v.into_iter().take(6).cloned().collect()
    }
    fn city(&mut self, z: String, cx: &mut Context<Self>) {
        if !self.kept.cities.contains(&z) {
            self.kept.cities.push(z)
        }
        self.find.update(cx, |i, cx| i.set("", cx));
        self.keep();
        cx.notify()
    }

    fn alarm(&mut self, id: u64, f: impl FnOnce(&mut Alarm), cx: &mut Context<Self>) {
        let Some(a) = self.kept.alarms.iter_mut().find(|a| a.id == id) else {
            return;
        };
        f(a);
        let a = a.clone();
        self.keep();
        cx.notify();
        // many presses make one change
        let b = a.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            if !this
                .read_with(cx, |s, _| s.kept.alarms.contains(&b))
                .unwrap_or(false)
            {
                return;
            }
            let r = coral::off(move || arrange(&b)).await;
            if let Err(e) = r {
                this.update(cx, |s, cx| s.wrong(e, cx)).ok();
            }
        })
        .detach();
        let _ = a;
    }

    fn timer_left(&self) -> i64 {
        match (self.kept.ends, self.kept.left) {
            (Some(e), _) => (e - Timestamp::now().as_second()).max(0),
            (_, Some(l)) => l,
            _ => self.kept.total,
        }
    }
    fn timer_go(&mut self, cx: &mut Context<Self>) {
        if self.kept.ends.take().is_some_and(|e| {
            self.kept.left = Some((e - Timestamp::now().as_second()).max(1));
            true
        }) {
            later(cx, || hush("reef-timer"), |_, _, _| {})
        } else {
            let l = self.kept.left.take().unwrap_or(self.kept.total);
            if l < 1 {
                return;
            }
            self.kept.ends = Some(Timestamp::now().as_second() + l);
            later(
                cx,
                move || later_ring("reef-timer", l, "timer"),
                |s, r, cx| {
                    if let Err(e) = r {
                        s.wrong(e, cx)
                    }
                },
            );
        }
        self.keep();
        cx.notify();
    }
    fn timer_set(&mut self, by: i64, cx: &mut Context<Self>) {
        if self.kept.ends.is_none() {
            self.kept.left = None;
            self.kept.total = (self.kept.total + by).clamp(0, 359_999);
            self.keep();
            cx.notify()
        }
    }

    fn watch(&self) -> Duration {
        self.ran + self.since.map_or(Duration::ZERO, |s| s.elapsed())
    }
    fn watch_go(&mut self) {
        match self.since.take() {
            Some(s) => self.ran += s.elapsed(),
            None => self.since = Some(Instant::now()),
        }
    }
    fn lap(&mut self) {
        if self.since.is_some() {
            self.laps.push(self.watch())
        }
    }

    // ─── drawing ───

    fn cities_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let now = ZonedDateTime::now();
        let ms = Timestamp::now().subsec_millisecond() as f32 / 1000.;
        let hands = [
            (now.hour() as f32 % 12. + now.minute() as f32 / 60.) / 12.,
            (now.minute() as f32 + now.second() as f32 / 60.) / 60.,
            (now.second() as f32 + ms) / 60.,
        ];
        let (ink, soft_, acc) = (t.fg, t.muted.alpha(0.5), t.accent);
        let face = canvas(
            |_, _, _| {},
            move |b, _, w, _| {
                let (c, r) = (b.center(), f32::from(b.size.width) / 2.);
                let at = |k: f32, l: f32| {
                    let a = k * std::f32::consts::TAU;
                    point(c.x + px(a.sin() * r * l), c.y - px(a.cos() * r * l))
                };
                let mut line = |a, z, wide: f32, col: Hsla| {
                    let mut p = PathBuilder::stroke(px(wide));
                    p.move_to(a);
                    p.line_to(z);
                    if let Ok(p) = p.build() {
                        w.paint_path(p, col)
                    }
                };
                for i in 0..60 {
                    let k = i as f32 / 60.;
                    if i % 5 == 0 {
                        line(at(k, 0.84), at(k, 0.94), 3., ink.alpha(0.75))
                    } else {
                        line(at(k, 0.91), at(k, 0.94), 1.4, soft_)
                    }
                }
                line(at(hands[0], -0.08), at(hands[0], 0.5), 6., ink);
                line(at(hands[1], -0.08), at(hands[1], 0.76), 4., ink);
                line(at(hands[2], -0.14), at(hands[2], 0.82), 2., acc);
                w.paint_quad(
                    fill(Bounds::centered_at(c, size(px(11.), px(11.))), acc).corner_radii(px(6.)),
                );
            },
        )
        .size_full();
        let q = self.find.read(cx).text().to_string();
        let found = self.zones_for(&q);
        let name = |z: &str| z.rsplit('/').next().unwrap_or(z).replace('_', " ");
        let here = now.offset().seconds();
        let rows: Vec<AnyElement> = self
            .kept
            .cities
            .clone()
            .into_iter()
            .enumerate()
            .filter_map(|(i, z)| {
                let x = Timestamp::now().to_zoned_datetime(TimeZone::get(&z).ok()?);
                let d = (x.offset().seconds() - here) / 60;
                let far = if d == 0 {
                    "the same time".into()
                } else {
                    format!("{}{}", if d > 0 { "+" } else { "−" }, span(d.abs() as i64))
                };
                let day = match x.date().cmp(&now.date()) {
                    std::cmp::Ordering::Less => ", yesterday",
                    std::cmp::Ordering::Greater => ", tomorrow",
                    _ => "",
                };
                Some(
                    card(t)
                        .flex_none()
                        .h(px(66.))
                        .px(px(18.))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(icon(
                            if (7..20).contains(&x.hour()) {
                                "sun"
                            } else {
                                "moon"
                            },
                            19.,
                            t.accent,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    one(name(&z))
                                        .text_size(px(15.))
                                        .font_weight(FontWeight::SEMIBOLD),
                                )
                                .child(soft(format!("{far}{day}"), t)),
                        )
                        .child(bold(x.strftime("%H:%M").to_string(), 22.))
                        .child(
                            round(("city-x", i), "x", 26., false, t).on_click(cx.listener(
                                move |s, _, _, cx| {
                                    s.kept.cities.remove(i);
                                    s.keep();
                                    cx.notify()
                                },
                            )),
                        )
                        .into_any_element(),
                )
            })
            .collect();
        div()
            .id("cities")
            .size_full()
            .overflow_y_scroll()
            .px(px(22.))
            .pb(px(20.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex_none()
                    .size(px(210.))
                    .rounded_full()
                    .bg(t.card)
                    .border_1()
                    .border_color(t.line)
                    .child(face),
            )
            .child(bold(now.strftime("%H:%M:%S").to_string(), 30.))
            .child(soft(
                now.strftime("%A, %-d %B").to_string().to_lowercase(),
                t,
            ))
            .child(
                div()
                    .w_full()
                    .max_w(px(520.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(rows)
                    .child(
                        field(t)
                            .child(icon("plus", 15., t.muted))
                            .child(self.find.clone()),
                    )
                    .children(found.into_iter().enumerate().map(|(i, z)| {
                        let y = z.clone();
                        side_row(
                            ("zone", i),
                            "world",
                            format!("{}  ·  {}", name(&z), z.split('/').next().unwrap_or("")),
                            false,
                            t,
                        )
                        .on_click(cx.listener(move |s, _, _, cx| s.city(y.clone(), cx)))
                    })),
            )
            .into_any_element()
    }

    fn alarm_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let now = ZonedDateTime::now();
        let rows: Vec<AnyElement> = self
            .kept
            .alarms
            .clone()
            .into_iter()
            .map(|a| {
                let (id, open) = (a.id, self.open == Some(a.id));
                let n = id as usize;
                let days = if !a.days.contains(&true) {
                    "once".to_string()
                } else if a.days == [true; 7] {
                    "every day".into()
                } else if a.days == [true, true, true, true, true, false, false] {
                    "on workdays".into()
                } else {
                    DAYS.iter()
                        .zip(a.days)
                        .filter(|d| d.1)
                        .map(|d| *d.0)
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                let when = if a.on {
                    until(&a, &now)
                        .map(|m| format!("  ·  in {}", span(m)))
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                let big = |s: String| {
                    div()
                        .text_size(px(38.))
                        .line_height(px(46.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(if a.on { t.fg } else { t.muted })
                        .child(s)
                };
                let step =
                    |x: &'static str, ico: &'static str, h: i8, m: i8, cx: &mut Context<Self>| {
                        round((x, n), ico, 28., false, t).on_click(cx.listener(
                            move |s, _, _, cx| {
                                s.alarm(
                                    id,
                                    |a| {
                                        a.hour = (a.hour + h).rem_euclid(24);
                                        a.minute = (a.minute + m).rem_euclid(60);
                                        a.on = true
                                    },
                                    cx,
                                )
                            },
                        ))
                    };
                let mut c = card(t)
                    .flex_none()
                    .p(px(18.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(14.))
                            .child(
                                div()
                                    .id(("open", n))
                                    .flex_1()
                                    .cursor_pointer()
                                    .child(big(format!("{:02}:{:02}", a.hour, a.minute)))
                                    .child(soft(format!("{days}{when}"), t))
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        s.open = if s.open == Some(id) { None } else { Some(id) };
                                        cx.notify()
                                    })),
                            )
                            .child(switch(("alarm", n), a.on, t).on_click(
                                cx.listener(move |s, _, _, cx| s.alarm(id, |a| a.on = !a.on, cx)),
                            )),
                    );
                if open {
                    c = c
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(soft("hour", t))
                                .child(step("h-", "minus", -1, 0, cx))
                                .child(step("h+", "plus", 1, 0, cx))
                                .child(soft("minute", t).ml(px(12.)))
                                .child(step("m-", "minus", 0, -1, cx))
                                .child(step("m+", "plus", 0, 1, cx))
                                .child(step("m5", "chevron-right", 0, 5, cx))
                                .child(div().flex_1())
                                .child(round(("alarm-x", n), "trash", 30., false, t).on_click(
                                    cx.listener(move |s, _, _, cx| {
                                        if let Some(i) =
                                            s.kept.alarms.iter().position(|a| a.id == id)
                                        {
                                            let mut a = s.kept.alarms.remove(i);
                                            a.on = false;
                                            s.keep();
                                            later(
                                                cx,
                                                move || arrange(&a),
                                                |s, r, cx| {
                                                    if let Err(e) = r {
                                                        s.wrong(e, cx)
                                                    }
                                                },
                                            )
                                        }
                                        cx.notify()
                                    }),
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(6.))
                                .children((0..7).map(|d| {
                                    chip(("day", n * 10 + d), DAYS[d], a.days[d], t).on_click(
                                        cx.listener(move |s, _, _, cx| {
                                            s.alarm(id, |a| a.days[d] = !a.days[d], cx)
                                        }),
                                    )
                                })),
                        );
                }
                c.into_any_element()
            })
            .collect();
        div()
            .id("alarms")
            .size_full()
            .overflow_y_scroll()
            .px(px(22.))
            .pb(px(20.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .when(rows.is_empty(), |d| {
                d.child(soft("no alarms", t).px(px(6.)))
            })
            .children(rows)
            .child(div().flex_none().pt(px(6.)).flex().justify_center().child(
                button("alarm-new", "new alarm", true, false, t).on_click(cx.listener(
                    |s, _, _, cx| {
                        let id = s.kept.alarms.iter().map(|a| a.id).max().unwrap_or(0) + 1;
                        s.kept.alarms.push(Alarm {
                            id,
                            hour: 8,
                            minute: 0,
                            days: [false; 7],
                            name: String::new(),
                            on: false,
                        });
                        s.open = Some(id);
                        s.alarm(id, |a| a.on = true, cx)
                    },
                )),
            ))
            .into_any_element()
    }

    fn ring(part: f32, c: Hsla, back: Hsla, wide: f32) -> impl IntoElement {
        canvas(
            |_, _, _| {},
            move |b, _, w, _| {
                let (m, r) = (b.center(), f32::from(b.size.width) / 2. - wide);
                let mut arc = |to: f32, c: Hsla| {
                    let n = ((to * 90.) as usize).max(2);
                    let mut p = PathBuilder::stroke(px(wide));
                    for i in 0..=n {
                        let a = to * i as f32 / n as f32 * std::f32::consts::TAU;
                        let x = point(m.x + px(a.sin() * r), m.y - px(a.cos() * r));
                        if i == 0 { p.move_to(x) } else { p.line_to(x) }
                    }
                    if let Ok(p) = p.build() {
                        w.paint_path(p, c)
                    }
                };
                arc(1., back);
                if part > 0.002 {
                    arc(part.min(1.), c)
                }
            },
        )
        .absolute()
        .size_full()
    }

    fn timer_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (left, goes) = (self.timer_left(), self.kept.ends.is_some());
        let part = glide(
            key("timer"),
            left as f32 / self.kept.total.max(1) as f32,
            400.,
            0.,
        );
        let fresh = !goes && self.kept.left.is_none();
        let line = |v: [(&'static str, i64); 5], cx: &mut Context<Self>| {
            div().flex().gap(px(6.)).children(v.map(|(n, b)| {
                chip(SharedString::from(format!("add{n}")), n, false, t)
                    .on_click(cx.listener(move |s, _, _, cx| s.timer_set(b, cx)))
            }))
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(22.))
            .child(
                div()
                    .relative()
                    .size(px(270.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Self::ring(part, t.accent, t.control, 11.))
                    .child(bold(hms(left), 46.)),
            )
            .child(
                div()
                    .h(px(66.))
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .items_center()
                    .when(fresh, |d| {
                        d.child(line(
                            [
                                ("+10 s", 10),
                                ("+1 min", 60),
                                ("+5 min", 300),
                                ("+15 min", 900),
                                ("+1 h", 3600),
                            ],
                            cx,
                        ))
                        .child(line(
                            [
                                ("−10 s", -10),
                                ("−1 min", -60),
                                ("−5 min", -300),
                                ("−15 min", -900),
                                ("to zero", -999_999),
                            ],
                            cx,
                        ))
                    }),
            )
            .child(
                div()
                    .flex()
                    .gap(px(9.))
                    .when(!fresh, |d| {
                        d.child(button("timer-no", "cancel", false, false, t).on_click(
                            cx.listener(|s, _, _, cx| {
                                s.kept.ends = None;
                                s.kept.left = None;
                                s.keep();
                                later(cx, || hush("reef-timer"), |_, _, _| {});
                                cx.notify()
                            }),
                        ))
                    })
                    .child(
                        button(
                            "timer-go",
                            if goes {
                                "pause"
                            } else if fresh {
                                "start"
                            } else {
                                "go on"
                            },
                            true,
                            false,
                            t,
                        )
                        .on_click(cx.listener(|s, _, _, cx| s.timer_go(cx))),
                    ),
            )
            .child(soft("it rings even when this window is closed", t))
            .into_any_element()
    }

    fn watch_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (d, goes) = (self.watch(), self.since.is_some());
        let show =
            |d: Duration| format!("{}.{:02}", hms(d.as_secs() as i64), d.subsec_millis() / 10);
        let mut last = Duration::ZERO;
        let laps: Vec<AnyElement> = self
            .laps
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let own = *l - last;
                last = *l;
                div()
                    .h(px(36.))
                    .px(px(16.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(t.line)
                    .child(soft(format!("{}", i + 1), t))
                    .child(show(own))
                    .child(soft(show(*l), t))
                    .into_any_element()
            })
            .rev()
            .collect();
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(20.))
            .pt(px(20.))
            .child(
                div()
                    .flex_none()
                    .relative()
                    .size(px(250.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Self::ring(
                        (d.as_secs_f32() % 60.) / 60.,
                        t.accent,
                        t.control,
                        11.,
                    ))
                    .child(
                        div()
                            .font_family(coral::theme::mono_font())
                            .text_size(px(33.))
                            .font_weight(FontWeight::BOLD)
                            .child(show(d)),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .gap(px(9.))
                    .child(
                        button("lap", if goes { "lap" } else { "to zero" }, false, false, t)
                            .on_click(cx.listener(|s, _, _, cx| {
                                if s.since.is_some() {
                                    s.lap()
                                } else {
                                    s.ran = Duration::ZERO;
                                    s.laps.clear()
                                }
                                cx.notify()
                            })),
                    )
                    .child(
                        button(
                            "watch-go",
                            if goes { "stop" } else { "start" },
                            true,
                            false,
                            t,
                        )
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.watch_go();
                            cx.notify()
                        })),
                    ),
            )
            .child(
                div()
                    .id("laps")
                    .w_full()
                    .max_w(px(420.))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(laps),
            )
            .into_any_element()
    }
}

impl Render for Clock {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = begin(self, window, cx);
        let body = match self.tab {
            0 => self.cities_view(&t, cx),
            1 => self.alarm_view(&t, cx),
            2 => self.timer_view(&t, cx),
            _ => self.watch_view(&t, cx),
        };
        let head = vec![
            space(),
            tabs(
                "tab",
                &["clock", "alarms", "timer", "stopwatch"],
                self.tab,
                80.,
                &t,
                cx,
                |s, i, _, _| s.tab = i,
            )
            .into_any_element(),
            space(),
        ];
        frame(self, Self::TITLE, head, body, window, &t, cx)
    }
}

/// what comes when the time is there
pub struct Ring {
    core: Core<Ring>,
    what: String,
    sound: Option<Child>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
impl Win for Ring {
    const TITLE: &'static str = "alarm";
    const ICON: &'static str = "alarm";
    fn core(&mut self) -> &mut Core<Self> {
        &mut self.core
    }
}
impl Drop for Ring {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(c) = &mut self.sound {
            c.kill().ok();
            c.wait().ok();
        }
    }
}
impl Ring {
    pub fn new(what: String, window: &mut Window, cx: &mut Context<Self>) -> Ring {
        // an alarm without days rings once
        let mut kept: Kept = store::read(&kept_file());
        if let Ok(id) = what.parse::<u64>()
            && let Some(a) = kept
                .alarms
                .iter_mut()
                .find(|a| a.id == id && !a.days.contains(&true))
        {
            a.on = false;
            let a = a.clone();
            store::write(&kept_file(), &kept);
            std::thread::spawn(move || arrange(&a));
        }
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        if !cfg!(test) {
            let s = stop.clone();
            // five minutes, louder with every time
            std::thread::spawn(move || {
                for i in 0..110 {
                    if s.load(std::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                    coral::desktop::sound(
                        "/usr/share/sounds/freedesktop/stereo/alarm-clock-elapsed.oga",
                        (0.25 + i as f32 * 0.05).min(1.),
                    );
                    std::thread::sleep(Duration::from_millis(700))
                }
            });
        }
        cx.spawn(async move |this, cx| {
            while this.update(cx, |_, cx| cx.notify()).is_ok() {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await
            }
        })
        .detach();
        window.activate_window();
        Ring {
            core: Core::new(window, cx),
            what,
            sound: None,
            stop,
        }
    }
}
impl Render for Ring {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = begin(self, window, cx);
        let k = (START.get_or_init(Instant::now).elapsed().as_secs_f32() * 9.).sin();
        motion::alive();
        let timer = self.what == "timer";
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(16.))
            .child(icon_as(
                if timer { "hourglass" } else { "alarm" },
                58.,
                t.accent,
                1. + 0.05 * k.abs(),
                k * 9.,
            ))
            .child(bold(
                ZonedDateTime::now().strftime("%H:%M").to_string(),
                44.,
            ))
            .child(soft(
                if timer {
                    "the time is over"
                } else {
                    "it is time"
                },
                &t,
            ))
            .child(
                div()
                    .pt(px(6.))
                    .flex()
                    .gap(px(9.))
                    .child(
                        button("again", "5 more minutes", false, false, &t).on_click(cx.listener(
                            |_, _, w, cx| {
                                later(cx, || later_ring("reef-again", 300, "timer"), |_, _, _| {});
                                w.remove_window()
                            },
                        )),
                    )
                    .child(
                        button("enough", "stop", true, false, &t)
                            .on_click(cx.listener(|_, _, w, _| w.remove_window())),
                    ),
            );
        frame(self, Self::TITLE, vec![space()], body, window, &t, cx)
    }
}
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

#[cfg(test)]
impl Clock {
    pub fn state(&self) -> (usize, usize, bool, i64, usize) {
        (
            self.kept.cities.len(),
            self.kept.alarms.len(),
            self.kept.ends.is_some(),
            self.timer_left(),
            self.laps.len(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    #[test]
    fn when() {
        let now: ZonedDateTime = "2026-12-28T09:30:00[Europe/Moscow]".parse().unwrap();
        let a = |h, m, days| Alarm {
            id: 3,
            hour: h,
            minute: m,
            days,
            name: String::new(),
            on: true,
        };
        assert_eq!(until(&a(9, 31, [false; 7]), &now), Some(1));
        assert_eq!(until(&a(9, 30, [false; 7]), &now), Some(1440));
        // a monday it is
        assert_eq!(
            until(
                &a(9, 0, [true, false, false, false, false, false, false]),
                &now
            ),
            Some(7 * 1440 - 30)
        );
        assert_eq!(
            until(
                &a(8, 0, [false, false, true, false, false, false, false]),
                &now
            ),
            Some(2 * 1440 - 90)
        );
        assert!(
            unit(&a(7, 5, [true, true, false, false, false, false, false]))
                .contains("OnCalendar=mon,tue *-*-* 07:05:00\n")
        );
        assert!(unit(&a(7, 5, [false; 7])).contains("OnCalendar=*-*-* 07:05:00\n"));
        assert_eq!(
            (span(1501), hms(3725), hms(59)),
            ("1 d 1 h 1 min".into(), "1:02:05".into(), "00:59".into())
        );
    }
}
