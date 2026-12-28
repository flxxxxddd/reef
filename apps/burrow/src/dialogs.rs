//! questions, sheets with fields, the palette, the settings
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::*;

use crate::apps::{self, App as Prog};
use crate::cmd::{self, Cmd};
use crate::files::{Files, Palette, Place, conf, off, set_conf};
use crate::input::{Input, InputEvent};
use crate::kit::*;
use crate::model::{self, Entry, Item, date_text, home, plural, size_text, tilde};
use crate::motion;
use crate::ops::{Answer, Job, Task as Work};
use crate::places::{self, Hurdle};
use crate::settings::Server;
use crate::theme::Theme;
use crate::thumbs::Thumbs;

type Act = Rc<dyn Fn(&mut Files, &mut Window, &mut Context<Files>)>;
type With = Rc<dyn Fn(&mut Files, String, &mut Window, &mut Context<Files>)>;

pub enum Dialog {
    Ask {
        title: String,
        text: String,
        ok: String,
        danger: bool,
        act: Act,
    },
    Password {
        title: String,
        text: String,
        input: Option<Entity<Input>>,
        act: With,
    },
    Bulk {
        items: Vec<Item>,
        mode: u8,
        case: u8,
        find: Entity<Input>,
        with: Entity<Input>,
        pattern: Entity<Input>,
        start: Entity<Input>,
    },
    Compress {
        paths: Vec<PathBuf>,
        name: Entity<Input>,
        format: usize,
        password: Entity<Input>,
    },
    OpenWith {
        paths: Vec<PathBuf>,
        mime: String,
        input: Entity<Input>,
        cursor: usize,
        always: bool,
        list: Arc<Vec<Prog>>,
        fit: Vec<String>,
    },
    Connect {
        address: Entity<Input>,
        user: Entity<Input>,
        pw: Entity<Input>,
        keep: bool,
        busy: bool,
        trouble: Option<Hurdle>,
    },
    Props {
        items: Vec<Entry>,
        mode: u32,
        mime: String,
        progs: Vec<Prog>,
        sums: BTreeMap<&'static str, String>,
        first: u32,
    },
    Settings,
    Keys,
}

pub const FORMATS: [(&str, &str); 5] = [
    ("zip", "opens everywhere"),
    ("7z", "small, may be locked whole"),
    ("tar.zst", "fast, for linux"),
    ("tar.gz", "for servers"),
    ("tar.xz", "smallest of the tar"),
];

impl Dialog {
    pub fn ask(title: &str, text: &str, ok: &str, danger: bool, act: Act) -> Dialog {
        Dialog::Ask {
            title: title.into(),
            text: text.into(),
            ok: ok.into(),
            danger,
            act,
        }
    }

    fn inputs(&self) -> Vec<Entity<Input>> {
        match self {
            Dialog::Password { input: Some(i), .. } => vec![i.clone()],
            Dialog::Bulk {
                mode: 0,
                find,
                with,
                ..
            } => vec![find.clone(), with.clone()],
            Dialog::Bulk {
                mode: 1,
                pattern,
                start,
                ..
            } => vec![pattern.clone(), start.clone()],
            Dialog::Compress {
                name,
                password,
                format,
                ..
            } => {
                if *format < 2 {
                    vec![name.clone(), password.clone()]
                } else {
                    vec![name.clone()]
                }
            }
            Dialog::OpenWith { input, .. } => vec![input.clone()],
            Dialog::Connect {
                address, user, pw, ..
            } => vec![address.clone(), user.clone(), pw.clone()],
            _ => vec![],
        }
    }
}

/// new names for many files; the last word says whether it can be used
pub fn bulk_names(
    items: &[Item],
    mode: u8,
    find: &str,
    with: &str,
    pattern: &str,
    start: usize,
    case: u8,
) -> Vec<(Item, String, bool)> {
    let mut v: Vec<(Item, String, bool)> = items
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let (stem, ext) = if e.dir {
                (e.name.as_str(), "")
            } else {
                model::split_name(&e.name)
            };
            let n = match mode {
                0 => {
                    if find.is_empty() {
                        e.name.clone()
                    } else {
                        format!("{}{ext}", stem.replace(find, with))
                    }
                }
                1 => {
                    let k = start + i;
                    let mut s = pattern
                        .replace("{name}", stem)
                        .replace("{date}", &date_only(e.mtime));
                    for w in (1..=6).rev() {
                        s = s.replace(&format!("{{{}}}", "n".repeat(w)), &format!("{k:0w$}"))
                    }
                    format!("{s}{ext}")
                }
                _ => match case {
                    0 => format!("{}{}", stem.to_lowercase(), ext.to_lowercase()),
                    1 => format!("{}{ext}", stem.to_uppercase()),
                    2 => {
                        let mut c = stem.chars();
                        format!(
                            "{}{ext}",
                            c.next()
                                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                                .unwrap_or_default()
                        )
                    }
                    _ => format!(
                        "{}{ext}",
                        stem.split_whitespace().collect::<Vec<_>>().join("_")
                    ),
                },
            };
            (e.clone(), n.trim().to_string(), true)
        })
        .collect();
    let mut count: std::collections::HashMap<PathBuf, usize> = Default::default();
    for (e, n, _) in &v {
        *count.entry(e.path.with_file_name(n)).or_default() += 1
    }
    let old: std::collections::HashSet<PathBuf> = items.iter().map(|e| e.path.clone()).collect();
    for (e, n, ok) in &mut v {
        let to = if n.is_empty() || n.contains('/') || n == "." || n == ".." {
            *ok = false;
            continue;
        } else {
            e.path.with_file_name(&*n)
        };
        *ok = count[&to] == 1 && (old.contains(&to) || std::fs::symlink_metadata(&to).is_err());
    }
    v
}

fn date_only(t: i64) -> String {
    jiff::Timestamp::from_second(t)
        .map(|t| {
            t.to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_default()
}

fn user_name(id: u32, file: &str) -> String {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|t| {
            t.lines().find_map(|l| {
                let p: Vec<&str> = l.split(':').collect();
                (p.get(2)? == &id.to_string()).then(|| p[0].to_string())
            })
        })
        .unwrap_or_else(|| id.to_string())
}

impl Files {
    pub fn dialog(&mut self, d: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.palette = None;
        window.focus(&self.focus, cx);
        for i in d.inputs() {
            self.wire(&i, window, cx)
        }
        if let Dialog::Bulk {
            find,
            with,
            pattern,
            start,
            ..
        } = &d
        {
            for i in [find, with, pattern, start] {
                let i = i.clone();
                self.wire(&i, window, cx)
            }
        }
        if let Dialog::Compress { password, .. } = &d {
            let p = password.clone();
            self.wire(&p, window, cx)
        }
        if let Some(i) = d.inputs().first() {
            let f = i.read(cx).focus.clone();
            window.focus(&f, cx)
        }
        self.dialog = Some(d);
        cx.notify();
    }

    fn wire(&mut self, i: &Entity<Input>, window: &mut Window, cx: &mut Context<Self>) {
        cx.subscribe_in(i, window, |s, i, ev, w, cx| {
            let Some(d) = &mut s.dialog else { return };
            match ev {
                InputEvent::Submit => s.dialog_ok(w, cx),
                InputEvent::Cancel => s.dialog_close(w, cx),
                InputEvent::Changed => {
                    if let Dialog::OpenWith { cursor, .. } = d {
                        *cursor = 0
                    }
                }
                InputEvent::Up | InputEvent::Down => {
                    if let Dialog::OpenWith { cursor, .. } = d {
                        *cursor = if *ev == InputEvent::Down {
                            *cursor + 1
                        } else {
                            cursor.saturating_sub(1)
                        }
                    }
                }
                InputEvent::Tab(back) => {
                    let v = d.inputs();
                    if let Some(k) = v.iter().position(|x| x == i) {
                        let n = v.len();
                        let f = v[if *back { (k + n - 1) % n } else { (k + 1) % n }]
                            .read(cx)
                            .focus
                            .clone();
                        w.focus(&f, cx)
                    }
                }
                InputEvent::Blur => {}
            }
            cx.notify();
        })
        .detach();
    }

    pub fn dialog_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leaving = self.dialog.take().map(|d| (d, std::time::Instant::now()));
        window.focus(&self.focus, cx);
        cx.notify()
    }

    pub fn dialog_key(
        &mut self,
        k: &str,
        m: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match k {
            "escape" => self.dialog_close(window, cx),
            "enter" if !m.control => {
                if matches!(
                    self.dialog,
                    Some(Dialog::Settings | Dialog::Keys | Dialog::Props { .. })
                ) {
                    self.dialog_close(window, cx)
                } else {
                    self.dialog_ok(window, cx)
                }
            }
            _ => return self.focus.is_focused(window),
        }
        true
    }

    pub fn dialog_ok(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.dialog.take() else { return };
        let text = |i: &Entity<Input>, cx: &App| i.read(cx).text().to_string();
        window.focus(&self.focus, cx);
        match d {
            Dialog::Ask { act, .. } => act(self, window, cx),
            Dialog::Password {
                input: Some(i),
                act,
                ..
            } => {
                let t = text(&i, cx);
                act(self, t, window, cx)
            }
            Dialog::Bulk {
                items,
                mode,
                case,
                find,
                with,
                pattern,
                start,
            } => {
                let v = bulk_names(
                    &items,
                    mode,
                    &text(&find, cx),
                    &text(&with, cx),
                    &text(&pattern, cx),
                    text(&start, cx).trim().parse().unwrap_or(1),
                    case,
                );
                if v.iter().any(|x| !x.2) {
                    self.dialog = Some(Dialog::Bulk {
                        items,
                        mode,
                        case,
                        find,
                        with,
                        pattern,
                        start,
                    });
                    return;
                }
                let pairs: Vec<_> = v
                    .into_iter()
                    .filter(|(e, n, _)| e.name != *n)
                    .map(|(e, n, _)| (e.path.clone(), e.path.with_file_name(n)))
                    .collect();
                if !pairs.is_empty() {
                    self.work(Work::Rename { pairs }, cx);
                }
            }
            Dialog::Compress {
                paths,
                name,
                format,
                password,
            } => {
                let n = text(&name, cx).trim().replace('/', "-");
                let pw = text(&password, cx);
                if n.is_empty() {
                    self.dialog = Some(Dialog::Compress {
                        paths,
                        name,
                        format,
                        password,
                    });
                    return;
                }
                let Some(dir) = self
                    .pane()
                    .here()
                    .or_else(|| paths[0].parent().map(Path::to_path_buf))
                else {
                    return;
                };
                self.work(
                    Work::Compress {
                        src: paths,
                        out: dir.join(format!("{n}.{}", FORMATS[format].0)),
                        password: (format < 2 && !pw.is_empty()).then_some(pw),
                    },
                    cx,
                );
            }
            Dialog::OpenWith {
                paths,
                mime,
                input,
                cursor,
                always,
                list,
                fit,
            } => {
                let v = shown_apps(&list, &fit, input.read(cx).text());
                if let Some(a) = v.get(cursor.min(v.len().saturating_sub(1))) {
                    if always {
                        let (m, id) = (mime.clone(), a.id.clone());
                        std::thread::spawn(move || apps::set_default(&m, &id));
                    }
                    self.launch_with((*a).clone(), paths, cx);
                } else {
                    self.dialog = Some(Dialog::OpenWith {
                        paths,
                        mime,
                        input,
                        cursor,
                        always,
                        list,
                        fit,
                    })
                }
            }
            Dialog::Connect {
                address,
                user,
                pw,
                keep,
                trouble,
                ..
            } => {
                let mut a = text(&address, cx).trim().to_string();
                if a.is_empty() {
                    self.dialog = Some(Dialog::Connect {
                        address,
                        user,
                        pw,
                        keep,
                        trouble,
                        busy: false,
                    });
                    return;
                }
                if !a.contains("://") {
                    a = format!(
                        "{}{}",
                        if a.starts_with("//") {
                            "smb:"
                        } else {
                            "sftp://"
                        },
                        a.replace('\\', "/")
                    )
                }
                let trust = matches!(trouble, Some(Hurdle::Trust(_)));
                let (u, p) = (text(&user, cx), text(&pw, cx));
                self.dialog = Some(Dialog::Connect {
                    address,
                    user,
                    pw,
                    keep,
                    trouble: None,
                    busy: true,
                });
                self.connect(a, u, p, trust, window, cx);
            }
            d => self.dialog = Some(d),
        }
        cx.notify();
    }

    // ─── openers ───

    pub fn bulk(&mut self, items: Vec<Item>, window: &mut Window, cx: &mut Context<Self>) {
        let mut f = |t: &str, p: &str| {
            let (t, p) = (t.to_string(), p.to_string());
            cx.new(|cx| Input::new(&t, &p, window, cx))
        };
        let d = Dialog::Bulk {
            find: f("", "find"),
            with: f("", "put instead"),
            pattern: f("{name} {nn}", "pattern"),
            start: f("1", "from"),
            items,
            mode: 0,
            case: 0,
        };
        self.dialog(d, window, cx);
    }

    pub fn compress(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let n = if let [p] = &paths[..] {
            let n = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if p.is_dir() {
                n
            } else {
                model::split_name(&n).0.to_string()
            }
        } else {
            self.pane()
                .here()
                .map(|d| Place::Dir(d).title())
                .unwrap_or("archive".into())
        };
        let name = cx.new(|cx| {
            let mut i = Input::new(&n, "name", window, cx);
            i.select(0..n.len(), cx);
            i
        });
        let password = cx.new(|cx| {
            let mut i = Input::new("", "without a password", window, cx);
            i.secret = true;
            i
        });
        self.dialog(
            Dialog::Compress {
                paths,
                name,
                format: 0,
                password,
            },
            window,
            cx,
        );
    }

    pub fn open_with(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let mime = apps::mime_of(&paths[0]);
        let input = cx.new(|cx| Input::new("", "find a program", window, cx));
        let fit = apps::for_mime(&mime).into_iter().map(|a| a.id).collect();
        self.dialog(
            Dialog::OpenWith {
                paths,
                mime,
                input,
                cursor: 0,
                always: false,
                list: apps::all(true),
                fit,
            },
            window,
            cx,
        );
    }

    pub fn connect_dialog(&mut self, a: &str, window: &mut Window, cx: &mut Context<Self>) {
        let address = cx.new(|cx| Input::new(a, "smb://server/share or sftp://host", window, cx));
        let who = places::user_of(a).unwrap_or_else(|| std::env::var("USER").unwrap_or_default());
        let user = cx.new(|cx| Input::new(&who, "name", window, cx));
        let pw = cx.new(|cx| {
            let mut i = Input::new("", "password", window, cx);
            i.secret = true;
            i
        });
        self.dialog(
            Dialog::Connect {
                address,
                user,
                pw,
                keep: true,
                busy: false,
                trouble: None,
            },
            window,
            cx,
        );
    }

    pub fn connect(
        &mut self,
        a: String,
        user: String,
        pw: String,
        trust: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.side.busy.insert(a.clone());
        cx.notify();
        let named = places::with_user(&a, &user);
        cx.spawn_in(window, async move |this, cx| {
            let k = a.clone();
            let r = off(move || places::connect(&k, &user, &pw, trust)).await;
            this.update_in(cx, |s, w, cx| {
                s.side.busy.remove(&a);
                match r {
                    Ok(p) => {
                        if let Some(Dialog::Connect { keep, .. }) = &s.dialog {
                            if *keep
                                && !conf(cx)
                                    .servers
                                    .iter()
                                    .any(|x| x.address == a || x.address == named)
                            {
                                let name = a
                                    .split("://")
                                    .nth(1)
                                    .unwrap_or(&a)
                                    .trim_end_matches('/')
                                    .to_string();
                                set_conf(cx, |c| {
                                    c.servers.push(Server {
                                        name,
                                        address: named.clone(),
                                    })
                                })
                            }
                            s.dialog_close(w, cx);
                        }
                        s.look_around(false, cx);
                        s.go(Place::Dir(p), cx);
                    }
                    Err(h) => {
                        if !matches!(s.dialog, Some(Dialog::Connect { .. })) {
                            s.connect_dialog(&a, w, cx)
                        }
                        if let Some(Dialog::Connect {
                            busy, trouble, pw, ..
                        }) = &mut s.dialog
                        {
                            *busy = false;
                            *trouble = Some(h.clone());
                            if h == Hurdle::Login {
                                let f = pw.read(cx).focus.clone();
                                w.focus(&f, cx)
                            }
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn disconnect(&mut self, p: PathBuf, cx: &mut Context<Self>) {
        let all = places::twins(&p);
        for p in &all {
            self.leave(p, cx)
        }
        cx.spawn(async move |this, cx| {
            let r = off(move || {
                // every one of them, also after one that does not go
                let said: Vec<_> = all.iter().map(|p| places::disconnect(p)).collect();
                said.into_iter().collect::<Result<(), _>>()
            })
            .await;
            this.update(cx, |s, cx| {
                if let Err(e) = r {
                    s.say(e, "alert-triangle", true, None, cx)
                }
                s.look_around(false, cx)
            })
            .ok();
        })
        .detach();
    }

    /// nobody may stand in a place that goes away
    fn leave(&mut self, p: &Path, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self
            .tabs
            .iter()
            .flat_map(|t| &t.panes)
            .filter(|x| x.at.dir().is_some_and(|d| d.starts_with(p)))
            .map(|x| x.id)
            .collect();
        for i in ids {
            self.go_in(i, Place::Dir(home()), cx)
        }
    }

    pub fn phone(&mut self, p: places::Phone, cx: &mut Context<Self>) {
        self.side.busy.insert(p.id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let id = p.id.clone();
            let r = off(move || places::phone_files(&id)).await;
            this.update(cx, |s, cx| {
                s.side.busy.remove(&p.id);
                match r {
                    Ok(d) => s.go(Place::Dir(d), cx),
                    Err(e) => s.say(format!("{}: {e}", p.name), "alert-triangle", true, None, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn mount(&mut self, d: places::Disk, window: &mut Window, cx: &mut Context<Self>) {
        if d.locked {
            let dev = d.dev.clone();
            let i = cx.new(|cx| {
                let mut i = Input::new("", "password", window, cx);
                i.secret = true;
                i
            });
            return self.dialog(
                Dialog::Password {
                    title: format!("unlock {}", d.name),
                    text: "This disk is encrypted.".into(),
                    input: Some(i),
                    act: Rc::new(move |s, pw, _, cx| {
                        let dev = dev.clone();
                        s.mounting(
                            dev.clone(),
                            move || places::unlock(&dev, &pw).and_then(|d| places::mount(&d)),
                            cx,
                        )
                    }),
                },
                window,
                cx,
            );
        }
        let dev = d.dev.clone();
        self.mounting(d.dev, move || places::mount(&dev), cx);
    }

    fn mounting(
        &mut self,
        dev: String,
        f: impl FnOnce() -> Result<PathBuf, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.side.busy.insert(dev.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let r = off(f).await;
            this.update(cx, |s, cx| {
                s.side.busy.remove(&dev);
                s.look_around(false, cx);
                match r {
                    Ok(p) => s.go(Place::Dir(p), cx),
                    Err(e) => s.say(e, "alert-triangle", true, None, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn eject(&mut self, d: places::Disk, cx: &mut Context<Self>) {
        if let Some(m) = &d.mount {
            let m = m.clone();
            self.leave(&m, cx)
        }
        self.side.busy.insert(d.dev.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            // the watchers of the place let go first
            cx.background_executor()
                .timer(std::time::Duration::from_millis(150))
                .await;
            let k = d.clone();
            let r = off(move || places::eject(&k)).await;
            this.update(cx, |s, cx| {
                s.side.busy.remove(&d.dev);
                s.look_around(false, cx);
                match r {
                    Ok(()) => s.say(
                        if d.removable {
                            format!("{} can be taken out", d.name)
                        } else {
                            format!("{} is unmounted", d.name)
                        },
                        "check",
                        false,
                        None,
                        cx,
                    ),
                    Err(e) => s.say(format!("{}: {e}", d.name), "alert-triangle", true, None, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn ask_password(&mut self, id: u64, again: bool, cx: &mut Context<Self>) {
        let act: With = Rc::new(move |s, pw, _, cx| {
            if let Some(p) = s.find(id) {
                p.password = Some(pw)
            }
            s.load(id, false, cx)
        });
        // the window is not at hand here: the field comes with the first drawing
        self.dialog = Some(Dialog::Password {
            title: "the archive is locked".into(),
            text: if again {
                "This password does not fit.".into()
            } else {
                "It opens with a password.".into()
            },
            input: None,
            act,
        });
        cx.notify();
    }

    pub fn ask_archive_password(
        &mut self,
        j: &Arc<Job>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = j.task.clone();
        let again = matches!(
            &t,
            Work::Extract {
                password: Some(_),
                ..
            } | Work::Pull {
                password: Some(_),
                ..
            }
        );
        let i = cx.new(|cx| {
            let mut i = Input::new("", "password", window, cx);
            i.secret = true;
            i
        });
        self.dialog(
            Dialog::Password {
                title: "the archive is locked".into(),
                text: if again {
                    "This password does not fit.".into()
                } else {
                    "It opens with a password.".into()
                },
                input: Some(i),
                act: Rc::new(move |s, pw, _, cx| {
                    let mut t = t.clone();
                    match &mut t {
                        Work::Extract { password, .. } | Work::Pull { password, .. } => {
                            *password = Some(pw)
                        }
                        _ => {}
                    }
                    s.work(t, cx);
                }),
            },
            window,
            cx,
        );
    }

    pub fn extract_to(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let at = self.pane().at.clone();
        let paths: Vec<PathBuf> = self
            .pane()
            .picked()
            .iter()
            .map(|e| e.path.clone())
            .collect();
        let from = match &at {
            Place::Dir(d) => d.clone(),
            Place::Archive { file, .. } => {
                file.parent().map(Path::to_path_buf).unwrap_or_else(home)
            }
            _ => home(),
        };
        let me = cx.entity().downgrade();
        let acx = cx.to_async();
        let p = crate::picker::Picker::folder(
            "extract here",
            Box::new(move |r| {
                if let Some(d) = r.and_then(|r| r.paths.into_iter().next()) {
                    let mut acx = acx.clone();
                    // after the window of the choice is gone
                    acx.clone()
                        .spawn(async move |_| {
                            me.update(&mut acx, |s, cx| match &at {
                                Place::Archive { .. } => s.pull(Some(d), cx),
                                _ => {
                                    s.work(
                                        Work::Extract {
                                            src: paths,
                                            to: d,
                                            password: None,
                                        },
                                        cx,
                                    );
                                }
                            })
                            .ok();
                        })
                        .detach();
                }
            }),
        );
        crate::open_window(vec![Place::Dir(from)], vec![], Some(p), cx);
    }

    pub fn properties(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let items: Vec<Entry> = paths.iter().filter_map(|p| Entry::read(p)).collect();
        if items.is_empty() {
            return;
        }
        for e in items.iter().filter(|e| e.dir) {
            self.weigh(e.path.clone(), cx)
        }
        let mode = items[0].mode & 0o7777;
        let mime = apps::mime_of(&items[0].path);
        let progs = if items[0].dir {
            vec![]
        } else {
            apps::for_mime(&mime)
        };
        self.dialog(
            Dialog::Props {
                items,
                mode,
                first: mode,
                mime,
                progs,
                sums: BTreeMap::new(),
            },
            window,
            cx,
        );
    }

    // ─── drawing ───

    fn frame(&self, wide: f32, t: &Theme, cx: &mut Context<Self>, d: Div) -> AnyElement {
        div()
            .id("dialog-back")
            .absolute()
            .size_full()
            .occlude()
            .bg(t
                .bg
                .alpha(0.45 * motion::glide_from(motion::key("dim"), 0., 1., 200., 0.)))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, w, cx| s.dialog_close(w, cx)),
            )
            .child(rise(
                "dialog",
                sheet(t)
                    .id("sheet")
                    .w(px(wide))
                    .max_w(relative(0.94))
                    .max_h(relative(0.92))
                    .p(px(22.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(d)
                    .into_any_element()
                    .into_div(),
                360,
                t,
            ))
            .into_any_element()
    }

    pub fn dialog_view(
        &mut self,
        window: &mut Window,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if let Some(Dialog::Password {
            input: input @ None,
            ..
        }) = &mut self.dialog
        {
            let i = cx.new(|cx| {
                let mut i = Input::new("", "password", window, cx);
                i.secret = true;
                i
            });
            *input = Some(i.clone());
            self.wire(&i, window, cx);
            let f = i.read(cx).focus.clone();
            window.focus(&f, cx);
        }
        let (d, gone) = match self.dialog.take() {
            Some(d) => {
                self.leaving = None;
                (d, None)
            }
            None => {
                let (d, at) = self.leaving.take()?;
                let k = 1. - at.elapsed().as_secs_f32() / (0.13 * t.speed).max(0.001);
                if k <= 0. {
                    return None;
                }
                motion::alive();
                (d, Some((at, k)))
            }
        };
        let title = |s: &str| {
            div()
                .text_size(px(17.))
                .font_weight(FontWeight::BOLD)
                .child(s.to_string())
        };
        let soft = |s: &str| {
            div()
                .text_size(px(12.5))
                .text_color(t.muted)
                .child(s.to_string())
        };
        let no = button("no", "cancel", false, false, t)
            .on_click(cx.listener(|s, _, w, cx| s.dialog_close(w, cx)));
        let yes = |l: &str, danger: bool, cx: &mut Context<Self>| {
            button("yes", l, true, danger, t)
                .on_click(cx.listener(|s, _, w, cx| s.dialog_ok(w, cx)))
        };
        let feet = |a: Stateful<Div>, b: Stateful<Div>| {
            div()
                .flex()
                .justify_end()
                .gap(px(9.))
                .pt(px(6.))
                .child(a)
                .child(b)
        };
        let named = |l: &str, i: &Entity<Input>| {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .flex_1()
                .child(label(l, t))
                .child(field(t).child(i.clone()))
        };
        let out = match &d {
            Dialog::Ask {
                title: a,
                text,
                ok,
                danger,
                ..
            } => {
                let y = yes(ok, *danger, cx);
                self.frame(
                    400.,
                    t,
                    cx,
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(title(a))
                        .child(soft(text))
                        .child(feet(no, y)),
                )
            }
            Dialog::Password {
                title: a,
                text,
                input,
                ..
            } => {
                let y = yes("open", false, cx);
                self.frame(
                    400.,
                    t,
                    cx,
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(title(a))
                        .child(soft(text))
                        .children(
                            input.as_ref().map(|i| {
                                field(t).child(icon("key", 15., t.accent)).child(i.clone())
                            }),
                        )
                        .child(feet(no, y)),
                )
            }
            Dialog::Bulk {
                items,
                mode,
                case,
                find,
                with,
                pattern,
                start,
            } => {
                let v = bulk_names(
                    items,
                    *mode,
                    find.read(cx).text(),
                    with.read(cx).text(),
                    pattern.read(cx).text(),
                    start.read(cx).text().trim().parse().unwrap_or(1),
                    *case,
                );
                let bad = v.iter().filter(|x| !x.2).count();
                let new = v.iter().filter(|x| x.0.name != x.1).count();
                let modes = div().flex().gap(px(6.)).children(
                    ["replace", "pattern", "letters"]
                        .iter()
                        .enumerate()
                        .map(|(i, n)| {
                            chip(("mode", i), n, *mode == i as u8, t).on_click(cx.listener(
                                move |s, _, w, cx| {
                                    if let Some(d) = &mut s.dialog {
                                        if let Dialog::Bulk { mode, .. } = d {
                                            *mode = i as u8
                                        }
                                        if let Some(i) = d.inputs().first() {
                                            let f = i.read(cx).focus.clone();
                                            w.focus(&f, cx)
                                        } else {
                                            w.focus(&s.focus, cx)
                                        }
                                    }
                                    cx.notify()
                                },
                            ))
                        }),
                );
                let form = match mode {
                    0 => div()
                        .flex()
                        .gap(px(10.))
                        .child(named("find", find))
                        .child(named("put instead", with)),
                    1 => div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex()
                                .gap(px(10.))
                                .child(named("pattern", pattern))
                                .child(named("numbers from", start).max_w(px(120.))),
                        )
                        .child(soft(
                            "{name} the old name, {n} {nn} {nnn} the \
                number, {date} the day of the file",
                        )),
                    _ => div().flex().gap(px(6.)).children(
                        [
                            "lower case",
                            "UPPER CASE",
                            "First letter",
                            "spaces_to_lines",
                        ]
                        .iter()
                        .enumerate()
                        .map(|(i, n)| {
                            chip(("case", i), n, *case == i as u8, t).on_click(cx.listener(
                                move |s, _, _, cx| {
                                    if let Some(Dialog::Bulk { case, .. }) = &mut s.dialog {
                                        *case = i as u8
                                    }
                                    cx.notify()
                                },
                            ))
                        }),
                    ),
                };
                let th = t.clone();
                let list = uniform_list("bulk", v.len(), move |r, _, _| {
                    r.map(|i| {
                        let (e, n, ok) = &v[i];
                        div()
                            .h(px(28.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .text_size(px(12.5))
                            .child(one(e.name.clone()).flex_1().text_color(th.muted))
                            .child(icon("arrow-right", 13., th.muted.alpha(0.6)))
                            .child(one(n.clone()).flex_1().text_color(if !*ok {
                                th.danger
                            } else if e.name == *n {
                                th.muted
                            } else {
                                th.fg
                            }))
                    })
                    .collect::<Vec<_>>()
                })
                .h(px(260.));
                let y = yes(
                    &if bad > 0 {
                        format!("{} will not work", plural(bad, "name"))
                    } else {
                        format!("rename {new}")
                    },
                    false,
                    cx,
                )
                .when(bad > 0 || new == 0, |b| b.opacity(0.45));
                self.frame(
                    640.,
                    t,
                    cx,
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .child(title(&format!("rename {}", plural(items.len(), "item"))))
                        .child(modes)
                        .child(form)
                        .child(div().rounded(px(13.)).bg(t.field).py(px(4.)).child(list))
                        .child(feet(no, y)),
                )
            }
            Dialog::Compress {
                paths,
                name,
                format,
                password,
            } => {
                let f = *format;
                let y = yes("compress", false, cx);
                self.frame(
                    440.,
                    t,
                    cx,
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .child(title(&format!("compress {}", plural(paths.len(), "item"))))
                        .child(
                            div()
                                .flex()
                                .items_end()
                                .gap(px(8.))
                                .child(named("name", name))
                                .child(
                                    div()
                                        .h(px(36.))
                                        .flex()
                                        .items_center()
                                        .text_color(t.muted)
                                        .child(format!(".{}", FORMATS[f].0)),
                                ),
                        )
                        .child(div().flex().flex_wrap().gap(px(6.)).children(
                            FORMATS.iter().enumerate().map(|(i, x)| {
                                chip(("format", i), x.0, f == i, t).on_click(cx.listener(
                                    move |s, _, _, cx| {
                                        if let Some(Dialog::Compress { format, .. }) = &mut s.dialog
                                        {
                                            *format = i
                                        }
                                        cx.notify()
                                    },
                                ))
                            }),
                        ))
                        .child(soft(FORMATS[f].1))
                        .when(f < 2, |d| d.child(named("password", password)))
                        .child(feet(no, y)),
                )
            }
            Dialog::OpenWith {
                paths,
                mime,
                input,
                cursor,
                always,
                list,
                fit,
            } => {
                let v: Vec<Prog> = shown_apps(list, fit, input.read(cx).text())
                    .into_iter()
                    .cloned()
                    .collect();
                let at = (*cursor).min(v.len().saturating_sub(1));
                let (th, fits, on) = (t.clone(), fit.clone(), *always);
                let y = yes("open", false, cx);
                let rows = uniform_list(
                    "apps",
                    v.len(),
                    cx.processor(move |_, r: std::ops::Range<usize>, _, cx| {
                        r.map(|i| {
                            let a = &v[i];
                            let hover = th.control;
                            div()
                                .id(("app", i))
                                .h(px(38.))
                                .px(px(10.))
                                .rounded(px(11.))
                                .flex()
                                .items_center()
                                .gap(px(11.))
                                .cursor_pointer()
                                .when(i == at, |d| d.bg(th.accent.alpha(0.2)))
                                .hover(move |s| s.bg(hover))
                                .child(match &a.icon {
                                    Some(p) => img(p.clone()).size(px(24.)).into_any_element(),
                                    None => icon("app-window", 22., th.muted).into_any_element(),
                                })
                                .child(one(a.name.clone()).flex_1())
                                .when(fits.first() == Some(&a.id), |d| {
                                    d.child(label("opens it now", &th))
                                })
                                .when(fits.contains(&a.id) && fits.first() != Some(&a.id), |d| {
                                    d.child(label("knows this type", &th))
                                })
                                .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                                    if let Some(Dialog::OpenWith { cursor, .. }) = &mut s.dialog {
                                        *cursor = i
                                    }
                                    if e.click_count() == 2 {
                                        s.dialog_ok(w, cx)
                                    }
                                    cx.notify()
                                }))
                        })
                        .collect::<Vec<_>>()
                    }),
                )
                .h(px(320.));
                self.frame(
                    460.,
                    t,
                    cx,
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(13.))
                        .child(title(&if let [p] = &paths[..] {
                            format!(
                                "open {} with",
                                p.file_name().unwrap_or_default().to_string_lossy()
                            )
                        } else {
                            format!("open {} with", plural(paths.len(), "file"))
                        }))
                        .child(
                            field(t)
                                .child(icon("search", 15., t.muted))
                                .child(input.clone()),
                        )
                        .child(rows)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(soft(&format!("always for {mime}")))
                                .child(switch("always", on, t).on_click(cx.listener(
                                    |s, _, _, cx| {
                                        if let Some(Dialog::OpenWith { always, .. }) = &mut s.dialog
                                        {
                                            *always = !*always
                                        }
                                        cx.notify()
                                    },
                                ))),
                        )
                        .child(feet(no, y)),
                )
            }
            Dialog::Connect {
                address,
                user,
                pw,
                keep,
                busy,
                trouble,
            } => {
                let (keep, busy) = (*keep, *busy);
                let trust = matches!(trouble, Some(Hurdle::Trust(_)));
                let words = match trouble {
                    Some(Hurdle::Login) => Some("it wants a name and a password".to_string()),
                    Some(Hurdle::Trust(x)) => {
                        Some(format!("this computer is seen for the first time:\n{x}"))
                    }
                    Some(Hurdle::Failed(e)) => Some(e.clone()),
                    None => None,
                };
                let y = yes(
                    if busy {
                        "connecting…"
                    } else if trust {
                        "trust it"
                    } else {
                        "connect"
                    },
                    false,
                    cx,
                )
                .when(busy, |b| b.opacity(0.6));
                self.frame(
                    460.,
                    t,
                    cx,
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(13.))
                        .child(title("connect to a server"))
                        .child(named("address", address))
                        .child(
                            div()
                                .flex()
                                .gap(px(10.))
                                .child(named("name", user))
                                .child(named("password", pw)),
                        )
                        .child(soft(
                            "smb://  windows and nas  ·  sftp://  \
                ssh  ·  ftp://  ·  davs://  webdav",
                        ))
                        .children(words.map(|w| {
                            div()
                                .p(px(11.))
                                .rounded(px(12.))
                                .bg(if trust {
                                    t.accent.alpha(0.12)
                                } else {
                                    t.danger.alpha(0.12)
                                })
                                .text_size(px(12.5))
                                .child(w)
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(soft(
                                    "keep it in the places (without the \
                password)",
                                ))
                                .child(switch("keep", keep, t).on_click(cx.listener(
                                    |s, _, _, cx| {
                                        if let Some(Dialog::Connect { keep, .. }) = &mut s.dialog {
                                            *keep = !*keep
                                        }
                                        cx.notify()
                                    },
                                ))),
                        )
                        .child(feet(no, y)),
                )
            }
            Dialog::Props {
                items,
                mode,
                first,
                mime,
                progs,
                sums,
            } => self.props_view(items, *mode, *first, mime, progs, sums, t, cx),
            Dialog::Settings => self.settings_view(t, cx),
            Dialog::Keys => {
                let mut groups: Vec<(&'static str, Vec<&cmd::Def>)> = vec![];
                for d in cmd::ALL.iter().filter(|d| !d.keys.is_empty()) {
                    match groups.iter_mut().find(|g| g.0 == d.group) {
                        Some(g) => g.1.push(d),
                        None => groups.push((d.group, vec![d])),
                    }
                }
                let one = |(g, v): (&'static str, Vec<&cmd::Def>)| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(label(g, t).text_color(t.accent).pb(px(4.)))
                        .children(v.into_iter().map(|d| {
                            div()
                                .h(px(27.))
                                .flex()
                                .items_center()
                                .gap(px(9.))
                                .text_size(px(12.5))
                                .child(icon(d.icon, 14., t.muted))
                                .child(one(d.title).flex_1())
                                .children(d.keys.iter().take(2).map(|k| keycap(&cmd::nice(k), t)))
                        }))
                };
                let (left, right): (Vec<_>, Vec<_>) = groups
                    .into_iter()
                    .partition(|g| matches!(g.0, "files" | "go"));
                let side = |v: Vec<(&'static str, Vec<&cmd::Def>)>| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(20.))
                        .children(v.into_iter().map(&one))
                };
                let body = div()
                    .id("keys")
                    .overflow_y_scroll()
                    .max_h(px(560.))
                    .flex()
                    .items_start()
                    .gap(px(30.))
                    .pr(px(12.))
                    .child(side(left))
                    .child(side(right));
                self.frame(
                    760.,
                    t,
                    cx,
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .child(title("keys"))
                        .child(soft("letters go to the file that begins with them"))
                        .child(body),
                )
            }
        };
        match gone {
            Some((at, k)) => {
                self.leaving = Some((d, at));
                Some(
                    div()
                        .absolute()
                        .size_full()
                        .top(px((1. - k) * 10.))
                        .opacity(k)
                        .child(out)
                        .into_any_element(),
                )
            }
            None => {
                self.dialog = Some(d);
                Some(out)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn props_view(
        &self,
        items: &[Entry],
        mode: u32,
        first: u32,
        mime: &str,
        progs: &[Prog],
        sums: &BTreeMap<&'static str, String>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let e = &items[0];
        let one_item = items.len() == 1;
        let thumb = Thumbs::get(e, false, cx);
        let line = |a: &str, b: String| {
            div()
                .flex()
                .justify_between()
                .gap(px(14.))
                .text_size(px(12.5))
                .child(div().flex_none().text_color(t.muted).child(a.to_string()))
                .child(one(b))
        };
        let (mut size, mut files, mut dirs, mut done) = (0, 0, 0, true);
        for e in items {
            if e.dir {
                match self.sizes.get(&e.path) {
                    Some(s) => {
                        size += s.0;
                        files += s.1;
                        dirs += s.2;
                        done &= s.3
                    }
                    None => done = false,
                }
            } else {
                size += e.size;
                files += 1
            }
        }
        let mine = e.uid == unsafe { libc::getuid() };
        let bit = |b: u32, n: &str, cx: &mut Context<Self>| {
            let on = mode & b != 0;
            div()
                .id(("bit", b as usize))
                .size(px(30.))
                .rounded(px(10.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .font_weight(FontWeight::BOLD)
                .bg(if on {
                    t.accent.alpha(0.25)
                } else {
                    t.control.alpha(0.05)
                })
                .text_color(if on { t.accent } else { t.muted.alpha(0.5) })
                .when(!mine, |d| d.opacity(0.5))
                .child(n.to_string())
                .when(mine, |d| {
                    d.cursor_pointer().on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(Dialog::Props { mode, .. }) = &mut s.dialog {
                            *mode ^= b
                        }
                        cx.notify()
                    }))
                })
        };
        let who = |n: &str, name: String, s: u32, cx: &mut Context<Self>| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .w(px(70.))
                        .text_size(px(12.5))
                        .text_color(t.muted)
                        .child(n.to_string()),
                )
                .child(one(name).flex_1().text_size(px(12.5)))
                .child(bit(0o4 << s, "r", cx))
                .child(bit(0o2 << s, "w", cx))
                .child(bit(0o1 << s, "x", cx))
        };
        let paths: Vec<PathBuf> = items.iter().map(|e| e.path.clone()).collect();
        let sum_rows = ["md5", "sha256"].map(|n| {
            let p = e.path.clone();
            match sums.get(n) {
                Some(v) => {
                    let c = v.clone();
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .text_size(px(12.))
                        .child(div().w(px(56.)).text_color(t.muted).child(n))
                        .child(
                            one(v.clone())
                                .flex_1()
                                .font_family(coral::theme::mono_font())
                                .text_size(px(10.5)),
                        )
                        .child(round(n, "copy", 24., false, t).on_click(cx.listener(
                            move |s, _, _, cx| {
                                crate::clip::text(&c);
                                s.say("in the clipboard", "copy", false, None, cx)
                            },
                        )))
                        .into_any_element()
                }
                None => div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(px(12.))
                    .child(div().flex_1().text_color(t.muted).child(n))
                    .child(
                        chip(n, "count", false, t).on_click(cx.listener(move |s, _, _, cx| {
                            if let Some(Dialog::Props { sums, .. }) = &mut s.dialog {
                                sums.insert(n, "counting…".into());
                            }
                            let q = p.clone();
                            cx.spawn(async move |this, cx| {
                                let v = off(move || {
                                    crate::preview::sum(
                                        q,
                                        if n == "md5" { "md5sum" } else { "sha256sum" },
                                    )
                                })
                                .await;
                                this.update(cx, |s, cx| {
                                    if let Some(Dialog::Props { sums, .. }) = &mut s.dialog {
                                        sums.insert(n, v.unwrap_or("it can't be read".into()));
                                    }
                                    cx.notify()
                                })
                                .ok();
                            })
                            .detach();
                            cx.notify()
                        })),
                    )
                    .into_any_element(),
            }
        });
        let now = progs
            .first()
            .map(|p| p.name.clone())
            .unwrap_or("nothing".into());
        let (m2, list) = (mime.to_string(), progs.to_vec());
        let card = || {
            div()
                .p(px(13.))
                .rounded(px(15.))
                .bg(t.card)
                .flex()
                .flex_col()
                .gap(px(8.))
        };
        let changed = mode != first;
        let body = div()
            .id("props")
            .overflow_y_scroll()
            .max_h(px(640.))
            .flex()
            .flex_col()
            .gap(px(11.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(15.))
                    .child(picture(e, 74., thumb, t))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::BOLD)
                                    .line_clamp(2)
                                    .child(if one_item {
                                        e.name.clone()
                                    } else {
                                        plural(items.len(), "item")
                                    }),
                            )
                            .child(
                                one(e.path.parent().map(tilde).unwrap_or_default())
                                    .text_size(px(12.))
                                    .text_color(t.muted),
                            ),
                    ),
            )
            .child(
                card()
                    .child(line(
                        "size",
                        format!("{}{}", size_text(size), if done { "" } else { "…" }),
                    ))
                    .when(one_item && !e.dir, |d| {
                        d.child(line("in bytes", e.size.to_string()))
                    })
                    .when(e.dir || !one_item, |d| {
                        d.child(line(
                            "inside",
                            format!(
                                "{}, {}",
                                plural(files as usize, "file"),
                                plural(
                                    (dirs as usize)
                                        .saturating_sub(items.iter().filter(|e| e.dir).count()),
                                    "folder"
                                )
                            ),
                        ))
                    })
                    .when(one_item, |d| {
                        d.child(line("type", format!("{}  ·  {mime}", e.kind.label())))
                            .child(line("changed", model::date_full(e.mtime)))
                            .child(line("made", model::date_full(e.btime)))
                            .when_some(e.link.clone(), |d, l| d.child(line("leads to", tilde(&l))))
                    }),
            )
            .when(one_item && !e.dir, |d| {
                d.child(
                    card().child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(12.5))
                            .child(div().text_color(t.muted).child("opens with"))
                            .child(
                                chip("prog", &now, false, t)
                                    .child(icon("chevron-down", 12., t.muted))
                                    .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                                        let m = list
                                            .iter()
                                            .take(14)
                                            .map(|a| {
                                                let (id, m, name) =
                                                    (a.id.clone(), m2.clone(), a.name.clone());
                                                Files::act(
                                                    a.name.clone(),
                                                    "app-window",
                                                    move |s, _, cx| {
                                                        let (id, m) = (id.clone(), m.clone());
                                                        std::thread::spawn(move || {
                                                            apps::set_default(&m, &id)
                                                        });
                                                        if let Some(Dialog::Props { progs, .. }) =
                                                            &mut s.dialog
                                                            && let Some(i) = progs
                                                                .iter()
                                                                .position(|p| p.name == name)
                                                        {
                                                            let p = progs.remove(i);
                                                            progs.insert(0, p)
                                                        }
                                                        cx.notify()
                                                    },
                                                )
                                            })
                                            .collect();
                                        s.show_menu(e.position(), m, w, cx)
                                    })),
                            ),
                    ),
                )
            })
            .child(
                card()
                    .child(who("owner", user_name(e.uid, "/etc/passwd"), 6, cx))
                    .child(who("group", user_name(e.gid, "/etc/group"), 3, cx))
                    .child(who("others", String::new(), 0, cx))
                    .child(line("as a number", format!("{:o}", mode & 0o7777))),
            )
            .when(one_item && !e.dir, |d| d.child(card().children(sum_rows)));
        self.frame(
            440.,
            t,
            cx,
            div().flex().flex_col().gap(px(13.)).child(body).child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(9.))
                    .child(
                        button(
                            "props-no",
                            if changed { "cancel" } else { "close" },
                            false,
                            false,
                            t,
                        )
                        .on_click(cx.listener(|s, _, w, cx| s.dialog_close(w, cx))),
                    )
                    .when(changed, |d| {
                        d.child(
                            button("props-yes", "set the permissions", true, false, t).on_click(
                                cx.listener(move |s, _, w, cx| {
                                    let items = paths.iter().map(|p| (p.clone(), mode)).collect();
                                    s.work(Work::Mode { items }, cx);
                                    s.dialog_close(w, cx)
                                }),
                            ),
                        )
                    }),
            ),
        )
    }

    fn settings_view(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let c = conf(cx).clone();
        let head = |s: &str| label(s, t).text_color(t.accent).pt(px(10.));
        let row = |a: &str, b: &str| {
            div()
                .min_h(px(42.))
                .flex()
                .items_center()
                .gap(px(14.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_size(px(13.)).child(a.to_string()))
                        .when(!b.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(t.muted)
                                    .child(b.to_string()),
                            )
                        }),
                )
        };
        macro_rules! sw {
            ($a:literal, $b:literal, $f:ident) => {
                row($a, $b).child(
                    switch(stringify!($f), c.$f, t)
                        .on_click(cx.listener(|_, _, _, cx| set_conf(cx, |c| c.$f = !c.$f))),
                )
            };
        }
        let terms: Vec<&str> = [
            "ghostty",
            "kitty",
            "foot",
            "alacritty",
            "wezterm",
            "konsole",
        ]
        .into_iter()
        .filter(|n| apps::which(n).is_some())
        .collect();
        let cur = apps::terminal(&c.terminal);
        let default = apps::for_mime("inode/directory")
            .first()
            .is_some_and(|a| a.id == "cloud.cyka.reef.burrow.desktop");
        let zoom = c.look.zoom;
        let motions = [("none", 0u8), ("calm", 1), ("lively", 2)];
        let airs = [("tight", 0.7f32), ("usual", 1.), ("airy", 1.5)];
        let edges = [("sharp", 5f32), ("soft", 15.), ("round", 26.)];
        let hues = div().flex().flex_wrap().gap(px(6.)).children(
            std::iter::once(None)
                .chain(crate::settings::HUES.iter().map(|h| Some(h.1)))
                .enumerate()
                .map(|(i, h)| {
                    let col = h.map(|h| t.hue(h)).unwrap_or(t.accent);
                    let id = ElementId::from(("hue", i));
                    let k = motion::key(&id);
                    let lit = motion::turn(motion::key((k, "on")), c.folder_hue == h, 300., 2.);
                    lively(
                        div()
                            .id(id)
                            .size(px(26.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .border_2()
                            .border_color(col.alpha(lit.clamp(0., 1.))),
                        k,
                    )
                    .child(
                        div()
                            .size(px((18. - 4. * lit) * motion::squeeze(k).min(1.1)))
                            .rounded_full()
                            .bg(col),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| set_conf(cx, |c| c.folder_hue = h)))
                }),
        );
        let now = self.pane().look.clone();
        let groups = ["places", "disks", "network", "tags"];
        let body = div()
            .id("settings")
            .overflow_y_scroll()
            .max_h(px(600.))
            .pr(px(6.))
            .flex()
            .flex_col()
            .child(head("how it looks"))
            .child(row("movement", "").children(motions.map(|(n, v)| {
                chip(("motion", v as usize), n, c.motion == v, t)
                    .on_click(cx.listener(move |_, _, _, cx| set_conf(cx, |c| c.motion = v)))
            })))
            .child(
                row("air between files", "").children(airs.into_iter().enumerate().map(
                    |(i, (n, v))| {
                        chip(("air", i), n, c.density == v, t).on_click(
                            cx.listener(move |_, _, _, cx| set_conf(cx, |c| c.density = v)),
                        )
                    },
                )),
            )
            .child(
                row("corners", "").children(edges.into_iter().enumerate().map(|(i, (n, v))| {
                    chip(("edge", i), n, c.corners == v, t)
                        .on_click(cx.listener(move |_, _, _, cx| set_conf(cx, |c| c.corners = v)))
                })),
            )
            .child(row("colour of folders", "one folder: right click, colour").child(hues))
            .when(!c.tints.is_empty(), |d| {
                d.child(
                    row(
                        "folders with a colour of their own",
                        &plural(c.tints.len(), "folder"),
                    )
                    .child(
                        chip("untint", "forget them", false, t)
                            .on_click(cx.listener(|_, _, _, cx| set_conf(cx, |c| c.tints.clear()))),
                    ),
                )
            })
            .child(row("on the left", "").children(groups.map(|n| {
                chip(
                    ("side-group", motion::key(n) as usize),
                    n,
                    !c.hidden_groups.contains(n),
                    t,
                )
                .on_click(cx.listener(move |_, _, _, cx| {
                    set_conf(cx, |c| {
                        if !c.hidden_groups.remove(n) {
                            c.hidden_groups.insert(n.into());
                        }
                    })
                }))
            })))
            .child(sw!(
                "line below",
                "how many files, free space, the size of pictures",
                status
            ))
            .child(
                row("the look of this folder", "view, order and size").child(
                    chip("everywhere", "use it everywhere", false, t).on_click(cx.listener(
                        move |s, _, _, cx| {
                            let l = now.clone();
                            set_conf(cx, |c| {
                                c.look = l.clone();
                                c.folders.clear()
                            });
                            for p in s.tabs.iter_mut().flat_map(|t| &mut t.panes) {
                                p.look = l.clone()
                            }
                            s.arrange_all(cx);
                            s.say("every folder looks like this one", "check", false, None, cx)
                        },
                    )),
                ),
            )
            .child(head("what is seen"))
            .child(sw!("hidden files", "names that begin with a dot", hidden))
            .child(sw!("folders first", "", dirs_first))
            .child(sw!("endings of names", ".png, .txt and so on", extensions))
            .child(sw!(
                "small pictures of files",
                "photos, films, books, covers of songs",
                previews
            ))
            .child(sw!(
                "every folder remembers its look",
                "off: one look for all",
                remember_folders
            ))
            .when(!c.folders.is_empty(), |d| {
                d.child(
                    row(
                        "folders with a look of their own",
                        &plural(c.folders.len(), "folder"),
                    )
                    .child(
                        chip("forget", "forget them", false, t).on_click(
                            cx.listener(|_, _, _, cx| set_conf(cx, |c| c.folders.clear())),
                        ),
                    ),
                )
            })
            .child(
                row("size of a picture in new folders", &format!("{zoom:.0} px")).children(
                    [("-", -8.), ("+", 8.)].map(|(n, d)| {
                        chip(n, n, false, t).on_click(cx.listener(move |_, _, _, cx| {
                            set_conf(cx, |c| c.look.zoom = (c.look.zoom + d).clamp(32., 256.))
                        }))
                    }),
                ),
            )
            .child(head("what is done"))
            .child(sw!("open with one click", "", single_click))
            .child(sw!("ask before the trash", "", ask_trash))
            .child(sw!("ask before deleting for good", "", ask_delete))
            .child(sw!("open the tabs of the last time", "", restore_tabs))
            .child(sw!(
                "sound in the quick look",
                "films and songs",
                sounds_in_preview
            ))
            .child(row("terminal", "").children(terms.into_iter().map(|n| {
                chip(n, n, cur == n, t).on_click(
                    cx.listener(move |_, _, _, cx| set_conf(cx, |c| c.terminal = n.into())),
                )
            })))
            .child(head("the system"))
            .child(
                row(
                    "folders open in this program",
                    if default {
                        "for every program"
                    } else {
                        "now another program does it"
                    },
                )
                .child(
                    switch("default", default, t)
                        .when(default, |s| s.opacity(0.6))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            if !default {
                                apps::set_default(
                                    "inode/directory",
                                    "cloud.cyka.reef.burrow.desktop",
                                );
                                apps::all(true);
                                cx.notify()
                            }
                        })),
                ),
            )
            .child(
                row(
                    "small pictures kept on the disk",
                    "~/.cache/thumbnails, shared with other programs",
                )
                .child(
                    chip("clear", "read them anew", false, t)
                        .on_click(cx.listener(|_, _, _, cx| Thumbs::clear(cx))),
                ),
            );
        self.frame(
            560.,
            t,
            cx,
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(17.))
                                .font_weight(FontWeight::BOLD)
                                .child("settings"),
                        )
                        .child(
                            round("set-x", "x", 28., false, t)
                                .on_click(cx.listener(|s, _, w, cx| s.dialog_close(w, cx))),
                        ),
                )
                .child(body),
        )
    }

    /// two files want one name
    pub fn question_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let j = self.asking.clone()?;
        let q = j.ask.lock().unwrap().clone()?;
        let (a, b) = (Entry::read(&q.from), Entry::read(&q.to));
        let newer = a.as_ref().zip(b.as_ref()).map(|(a, b)| a.mtime > b.mtime);
        let mut side = |e: Option<Entry>, what: &str, new: bool| {
            div()
                .flex_1()
                .min_w_0()
                .p(px(13.))
                .rounded(px(16.))
                .bg(t.card)
                .flex()
                .flex_col()
                .items_center()
                .gap(px(7.))
                .child(label(what, t))
                .children(e.map(|e| {
                    let th = Thumbs::get(&e, false, cx);
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(5.))
                        .child(picture(&e, 84., th, t))
                        .child(div().text_size(px(12.5)).child(if e.dir {
                            "folder".to_string()
                        } else {
                            size_text(e.size)
                        }))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(if new { t.accent } else { t.muted })
                                .child(format!(
                                    "{}{}",
                                    date_text(e.mtime),
                                    if new { ", newer" } else { "" }
                                )),
                        )
                }))
        };
        let (l, r) = (
            side(b, "is there", newer == Some(false)),
            side(a, "comes", newer == Some(true)),
        );
        let name =
            q.to.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
        let place =
            q.to.parent()
                .map(|p| Place::Dir(p.into()).title())
                .unwrap_or_default();
        let on = self.ask_all;
        let mut v = vec![];
        if q.dirs {
            v.push(("join them", Answer::Merge, true))
        } else {
            v.push(("replace", Answer::Replace, false));
            v.push(("the newer one", Answer::Newer, false))
        }
        v.push(("skip", Answer::Skip, false));
        v.push(("keep both", Answer::Both, !q.dirs));
        let d = sheet(t)
            .w(px(500.))
            .max_w(relative(0.94))
            .p(px(22.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .text_size(px(17.))
                    .font_weight(FontWeight::BOLD)
                    .child(format!("“{name}” is already in {place}")),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(t.muted)
                    .child(if q.dirs {
                        "Two folders with one name. Joined, they keep everything that is in both."
                    } else {
                        "What is replaced goes to the trash and comes back with undo."
                    }),
            )
            .child(div().flex().gap(px(10.)).child(l).child(r))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(12.5))
                    .text_color(t.muted)
                    .child("the same for all that follow")
                    .child(
                        switch("ask-all", on, t).on_click(cx.listener(|s, _, _, cx| {
                            s.ask_all = !s.ask_all;
                            cx.notify()
                        })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        button("stop-all", "stop", false, false, t)
                            .on_click(cx.listener(|s, _, w, cx| s.answer(Answer::Stop, w, cx))),
                    )
                    .children(v.into_iter().map(|(n, a, loud)| {
                        button(n, n, loud, false, t)
                            .on_click(cx.listener(move |s, _, w, cx| s.answer(a, w, cx)))
                    })),
            );
        Some(
            div()
                .absolute()
                .size_full()
                .occlude()
                .bg(t.bg.alpha(0.45))
                .flex()
                .items_center()
                .justify_center()
                .child(rise(("question", j.id as usize), d, 360, t))
                .into_any_element(),
        )
    }

    // ─── the palette ───

    pub fn begin_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| Input::new("", "a command, or a folder", window, cx));
        let sub = cx.subscribe_in(&input, window, |s, i, ev, w, cx| {
            let n = palette(i.read(cx).text(), cx).len();
            let Some(p) = &mut s.palette else { return };
            match ev {
                InputEvent::Changed => {
                    p.cursor = 0;
                    p.scroll.scroll_to_item(0, ScrollStrategy::Top)
                }
                InputEvent::Down if n > 0 => {
                    p.cursor = (p.cursor + 1) % n;
                    p.scroll.scroll_to_item(p.cursor, ScrollStrategy::Nearest)
                }
                InputEvent::Up if n > 0 => {
                    p.cursor = (p.cursor + n - 1) % n;
                    p.scroll.scroll_to_item(p.cursor, ScrollStrategy::Nearest)
                }
                InputEvent::Submit => {
                    let k = p.cursor;
                    s.palette_take(k, w, cx)
                }
                InputEvent::Cancel => {
                    s.palette = None;
                    w.focus(&s.focus, cx)
                }
                InputEvent::Blur => s.palette = None,
                _ => {}
            }
            cx.notify();
        });
        let f = input.read(cx).focus.clone();
        self.palette = Some(Palette {
            input,
            cursor: 0,
            scroll: UniformListScrollHandle::new(),
            _sub: sub,
        });
        window.focus(&f, cx);
        cx.notify();
    }

    fn palette_take(&mut self, k: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.palette.take() else { return };
        window.focus(&self.focus, cx);
        match palette(p.input.read(cx).text(), cx).into_iter().nth(k) {
            Some(Found::Cmd(c)) => self.run(c, window, cx),
            Some(Found::Dir(d)) => self.go(Place::Dir(d), cx),
            None => {}
        }
        cx.notify();
    }

    pub fn palette_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette.as_ref()?;
        let v = palette(p.input.read(cx).text(), cx);
        let (at, n, scroll, input, th) = (
            p.cursor,
            v.len(),
            p.scroll.clone(),
            p.input.clone(),
            t.clone(),
        );
        let list = uniform_list(
            "palette",
            n,
            cx.processor(move |_, r: std::ops::Range<usize>, _, cx| {
                r.map(|i| {
                    let hover = th.control;
                    let (ic, a, b) = match &v[i] {
                        Found::Cmd(c) => {
                            let d = cmd::def(*c);
                            (
                                d.icon,
                                d.title.to_string(),
                                d.keys.first().map(|k| cmd::nice(k)).unwrap_or_default(),
                            )
                        }
                        Found::Dir(d) => ("folder", tilde(d), String::new()),
                    };
                    div()
                        .id(("p", i))
                        .w(px(526.))
                        .h(px(38.))
                        .mx(px(6.))
                        .px(px(12.))
                        .rounded(px(12.))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .cursor_pointer()
                        .when(i == at, |d| d.bg(th.accent.alpha(0.2)))
                        .hover(move |s| s.bg(hover))
                        .child(icon(ic, 17., if i == at { th.accent } else { th.muted }))
                        .child(one(a).flex_1())
                        .when(!b.is_empty(), |d| d.child(keycap(&b, &th)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |s, _, w, cx| {
                                cx.stop_propagation();
                                s.palette_take(i, w, cx)
                            }),
                        )
                })
                .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&scroll)
        .h(px((n as f32 * 38.).min(380.)));
        let d = sheet(t)
            .w(px(540.))
            .pb(px(6.))
            .child(
                div()
                    .h(px(54.))
                    .px(px(18.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .text_size(px(15.))
                    .child(icon("command", 18., t.accent))
                    .child(input),
            )
            .child(div().h(px(1.)).mx(px(14.)).mb(px(6.)).bg(t.line))
            .child(if n > 0 {
                list.into_any_element()
            } else {
                div()
                    .h(px(60.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(t.muted)
                    .child("nothing like that")
                    .into_any_element()
            });
        Some(
            div()
                .absolute()
                .size_full()
                .occlude()
                .flex()
                .justify_center()
                .pt(px(80.))
                .items_start()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, w, cx| {
                        s.palette = None;
                        w.focus(&s.focus, cx);
                        cx.notify()
                    }),
                )
                .child(rise("palette-rise", d, 320, t))
                .into_any_element(),
        )
    }
}

/// `rise` takes a plain box
trait IntoDiv {
    fn into_div(self) -> Div;
}
impl IntoDiv for AnyElement {
    fn into_div(self) -> Div {
        div()
            .max_h(relative(1.))
            .flex()
            .justify_center()
            .items_center()
            .size_full()
            .child(self)
    }
}

#[derive(Clone)]
enum Found {
    Cmd(Cmd),
    Dir(PathBuf),
}

fn score(name: &str, q: &str) -> Option<i32> {
    if q.is_empty() {
        return Some(0);
    }
    let n = name.to_lowercase();
    if let Some(i) = n.find(q) {
        return Some(
            100 - (i as i32).min(50)
                + if n[..i].ends_with([' ', '/']) || i == 0 {
                    40
                } else {
                    0
                },
        );
    }
    let mut c = n.chars();
    q.chars()
        .filter(|x| *x != ' ')
        .all(|x| c.any(|y| y == x))
        .then_some(10)
}

fn palette(q: &str, cx: &App) -> Vec<Found> {
    let q = q.trim().to_lowercase();
    if q.starts_with(['/', '~']) {
        return crate::files::complete(&q)
            .into_iter()
            .map(Found::Dir)
            .collect();
    }
    let mut v: Vec<(i32, Found)> = cmd::ALL
        .iter()
        .filter_map(|d| score(d.title, &q).map(|s| (s + 3, Found::Cmd(d.cmd))))
        .collect();
    let m = &cx.global::<crate::files::Mem>().0;
    for (i, d) in conf(cx)
        .places
        .iter()
        .chain(&m.visited)
        .take(120)
        .enumerate()
    {
        if v.iter().any(|x| matches!(&x.1, Found::Dir(o) if o == d)) {
            continue;
        }
        if q.is_empty() && i > 8 {
            break;
        }
        let name = d
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Some(s) = score(&name, &q)
            .map(|s| s + 2)
            .or_else(|| score(&tilde(d), &q).filter(|s| *s > 20).map(|s| s - 60))
        {
            v.push((s, Found::Dir(d.clone())))
        }
    }
    v.sort_by_key(|x| -x.0);
    v.into_iter().map(|x| x.1).collect()
}

fn shown_apps<'a>(list: &'a [Prog], fit: &[String], q: &str) -> Vec<&'a Prog> {
    let q = q.trim().to_lowercase();
    let mut v: Vec<&Prog> = list
        .iter()
        .filter(|a| {
            (a.shown || fit.contains(&a.id)) && (q.is_empty() || a.name.to_lowercase().contains(&q))
        })
        .collect();
    v.sort_by_key(|a| fit.iter().position(|f| *f == a.id).unwrap_or(usize::MAX));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    fn it(n: &str) -> Item {
        Arc::new(Entry {
            path: Path::new("/nowhere").join(n),
            name: n.into(),
            dir: false,
            link: None,
            broken: false,
            hidden: false,
            size: 0,
            mtime: 0,
            btime: 0,
            mode: 0,
            uid: 0,
            gid: 0,
            kind: model::Kind::Text,
            tags: vec![],
            note: None,
            origin: None,
        })
    }
    #[test]
    fn many_names() {
        let v = [it("IMG 1.jpg"), it("IMG 2.jpg"), it("b.tar.gz")];
        let n = |m, f: &str, w: &str, p: &str, c| {
            bulk_names(&v, m, f, w, p, 9, c)
                .into_iter()
                .map(|x| (x.1, x.2))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            n(0, "IMG", "sea", "", 0),
            [
                ("sea 1.jpg".into(), true),
                ("sea 2.jpg".into(), true),
                ("b.tar.gz".into(), true)
            ]
        );
        assert_eq!(
            n(1, "", "", "trip {nn}", 0),
            [
                ("trip 09.jpg".into(), true),
                ("trip 10.jpg".into(), true),
                ("trip 11.tar.gz".into(), true)
            ]
        );
        assert_eq!(n(1, "", "", "same", 0)[0], ("same.jpg".into(), false));
        assert_eq!(n(2, "", "", "", 0)[0].0, "img 1.jpg");
        assert_eq!(n(2, "", "", "", 3)[0].0, "IMG_1.jpg");
        assert!(!n(0, "IMG 1", "", "", 0)[0].1 || n(0, "IMG 1", "", "", 0)[0].0 == ".jpg");
    }
}
