//! monitor: what runs, how hard the computer works, what starts by itself
use std::collections::{HashMap, HashSet, VecDeque};
use std::os::unix::fs::MetadataExt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use coral::input::{Input, InputEvent};
use coral::kit::*;
use coral::menu::MenuItem;
use coral::model::size_text;
use coral::motion::{glide, key, warm};
use coral::theme::Theme;
use coral::win::*;
use gpui::prelude::*;
use gpui::*;
use serde_json::{Value, json};

#[derive(Clone, Debug, Default)]
pub struct Proc {
    pub pid: i32,
    pub start: u64,
    pub name: String,
    pub cmd: String,
    pub uid: u32,
    pub cpu: f32,
    pub mem: u64,
    pub state: char,
}
#[derive(Clone, Debug, Default)]
pub struct Now {
    pub cpu: f32,
    pub cores: Vec<f32>,
    pub mem: (u64, u64),
    pub swap: (u64, u64),
    pub net: (f64, f64),
    pub disk: (f64, f64),
    pub gpu: Option<(f32, u64, u64, f32)>,
    pub heat: f32,
    pub procs: Vec<Proc>,
}

fn text(p: &str) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

/// "12 (a (b) c) S 1 …": the name may hold anything
pub fn stat(t: &str) -> Option<(i32, String, char, u64, u64)> {
    let (a, z) = (t.find('(')?, t.rfind(')')?);
    let v: Vec<&str> = t[z + 1..].split_whitespace().collect();
    Some((
        t[..a].trim().parse().ok()?,
        t[a + 1..z].into(),
        v.first()?.chars().next()?,
        v.get(11)?.parse::<u64>().ok()? + v.get(12)?.parse::<u64>().ok()?,
        v.get(19)?.parse().ok()?,
    ))
}

#[derive(Default)]
struct Meter {
    cores: Vec<(u64, u64)>,
    net: (u64, u64),
    disk: (u64, u64),
    ticks: HashMap<(i32, u64), u64>,
    at: Option<Instant>,
    nvidia: Option<bool>,
    gpu: Option<(f32, u64, u64, f32)>,
    turn: u32,
    heat: Option<std::path::PathBuf>,
}

impl Meter {
    fn read(&mut self) -> Now {
        let secs = self
            .at
            .replace(Instant::now())
            .map_or(1., |a| a.elapsed().as_secs_f64().max(0.05));
        let first = self.cores.is_empty();
        let cores: Vec<(u64, u64)> = text("/proc/stat")
            .lines()
            .take_while(|l| l.starts_with("cpu"))
            .map(|l| {
                let v: Vec<u64> = l
                    .split_whitespace()
                    .skip(1)
                    .take(8)
                    .filter_map(|x| x.parse().ok())
                    .collect();
                let all: u64 = v.iter().sum();
                (all - v.get(3).unwrap_or(&0) - v.get(4).unwrap_or(&0), all)
            })
            .collect();
        let mut n = Now::default();
        let part = |a: &(u64, u64), b: &(u64, u64)| {
            (b.0.saturating_sub(a.0)) as f32 / (b.1.saturating_sub(a.1)).max(1) as f32
        };
        if !first {
            n.cores = self
                .cores
                .iter()
                .zip(&cores)
                .skip(1)
                .map(|(a, b)| part(a, b))
                .collect();
            n.cpu = part(&self.cores[0], &cores[0])
        }
        let count = cores.len().saturating_sub(1).max(1);
        self.cores = cores;
        let m: HashMap<String, u64> = text("/proc/meminfo")
            .lines()
            .filter_map(|l| {
                let (k, v) = l.split_once(':')?;
                Some((
                    k.into(),
                    v.split_whitespace().next()?.parse::<u64>().ok()? * 1024,
                ))
            })
            .collect();
        let g = |k: &str| m.get(k).copied().unwrap_or(0);
        n.mem = (
            g("MemTotal").saturating_sub(g("MemAvailable")),
            g("MemTotal"),
        );
        n.swap = (g("SwapTotal").saturating_sub(g("SwapFree")), g("SwapTotal"));
        // only what is a card, not the tunnels over it
        let net = text("/proc/net/dev")
            .lines()
            .skip(2)
            .filter_map(|l| {
                let (k, v) = l.split_once(':')?;
                let v: Vec<u64> = v
                    .split_whitespace()
                    .filter_map(|x| x.parse().ok())
                    .collect();
                std::path::Path::new(&format!("/sys/class/net/{}/device", k.trim()))
                    .exists()
                    .then(|| (v[0], v[8]))
            })
            .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        let disk = text("/proc/diskstats")
            .lines()
            .filter_map(|l| {
                let v: Vec<&str> = l.split_whitespace().collect();
                let d = v.get(2)?;
                (std::path::Path::new(&format!("/sys/block/{d}/device")).exists()).then_some(())?;
                Some((
                    v.get(5)?.parse::<u64>().ok()? * 512,
                    v.get(9)?.parse::<u64>().ok()? * 512,
                ))
            })
            .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        let speed = |a: (u64, u64), b: (u64, u64)| {
            (
                b.0.saturating_sub(a.0) as f64 / secs,
                b.1.saturating_sub(a.1) as f64 / secs,
            )
        };
        if !first {
            n.net = speed(self.net, net);
            n.disk = speed(self.disk, disk)
        }
        (self.net, self.disk) = (net, disk);
        if self.heat.is_none() {
            self.heat = std::fs::read_dir("/sys/class/hwmon")
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .find(|p| {
                    matches!(
                        std::fs::read_to_string(p.join("name"))
                            .unwrap_or_default()
                            .trim(),
                        "coretemp" | "k10temp" | "zenpower" | "cpu_thermal"
                    )
                })
                .map(|p| p.join("temp1_input"))
                .or(Some("/none".into()))
        }
        n.heat = self
            .heat
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| t.trim().parse::<f32>().ok())
            .unwrap_or(0.)
            / 1000.;
        // asking the card takes a while, every other time is enough
        if self.nvidia != Some(false) && self.turn % 2 == 0 {
            self.gpu = coral::thumbs::output(
                std::process::Command::new("nvidia-smi").args([
                    "--query-gpu=utilization.gpu,memory.used,memory.total,temperature.gpu",
                    "--format=csv,noheader,nounits",
                ]),
                3,
            )
            .and_then(|b| {
                let t = String::from_utf8_lossy(&b).into_owned();
                let v: Vec<f32> = t
                    .lines()
                    .next()?
                    .split(',')
                    .filter_map(|x| x.trim().parse().ok())
                    .collect();
                (v.len() == 4)
                    .then(|| (v[0] / 100., (v[1] as u64) << 20, (v[2] as u64) << 20, v[3]))
            });
            if self.nvidia.is_none() {
                self.nvidia = Some(self.gpu.is_some())
            }
        }
        if self.nvidia == Some(false) {
            self.gpu = (0..4)
                .map(|i| format!("/sys/class/drm/card{i}/device"))
                .find_map(|d| {
                    let r = |f: &str| text(&format!("{d}/{f}")).trim().parse::<u64>().ok();
                    Some((
                        r("gpu_busy_percent")? as f32 / 100.,
                        r("mem_info_vram_used").unwrap_or(0),
                        r("mem_info_vram_total").unwrap_or(0),
                        0.,
                    ))
                });
        }
        n.gpu = self.gpu;
        self.turn += 1;
        // SAFETY: plain questions about the system
        let (hz, page) = unsafe {
            (
                libc::sysconf(libc::_SC_CLK_TCK).max(1) as f64,
                libc::sysconf(libc::_SC_PAGESIZE).max(1) as u64,
            )
        };
        let mut ticks = HashMap::new();
        for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
            let f = e.file_name();
            let Some(pid) = f.to_str().filter(|s| s.as_bytes()[0].is_ascii_digit()) else {
                continue;
            };
            let Some((pid, comm, state, t, start)) = stat(&text(&format!("/proc/{pid}/stat")))
            else {
                continue;
            };
            let cmd = std::fs::read(format!("/proc/{pid}/cmdline"))
                .map(|b| {
                    String::from_utf8_lossy(&b)
                        .trim_end_matches('\0')
                        .replace('\0', " ")
                })
                .unwrap_or_default();
            // threads of the kernel are nobody's program
            if cmd.is_empty() {
                continue;
            }
            let mem = {
                let s = text(&format!("/proc/{pid}/statm"));
                let v: Vec<u64> = s
                    .split_whitespace()
                    .take(3)
                    .filter_map(|x| x.parse().ok())
                    .collect();
                if v.len() == 3 {
                    v[1].saturating_sub(v[2]) * page
                } else {
                    0
                }
            };
            let cpu = self.ticks.get(&(pid, start)).map_or(0., |o| {
                t.saturating_sub(*o) as f64 / hz / secs / count as f64
            }) as f32;
            ticks.insert((pid, start), t);
            n.procs.push(Proc {
                pid,
                start,
                name: called(&comm, &cmd),
                cmd,
                uid: e.metadata().map(|m| m.uid()).unwrap_or(0),
                cpu,
                mem,
                state,
            });
        }
        self.ticks = ticks;
        n
    }
}

/// the name a person knows: of the script, not of its python
pub fn called(comm: &str, cmd: &str) -> String {
    let base = |s: &str| s.rsplit('/').next().unwrap_or(s).to_string();
    let mut w = cmd.split(' ');
    let first = base(w.next().unwrap_or(""));
    if ["python", "node", "bash", "sh", "perl", "ruby", "java"]
        .iter()
        .any(|n| first.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.') == *n)
        && let Some(s) = w.find(|x| !x.starts_with('-') && !x.is_empty())
        && s.contains('/')
    {
        return base(s);
    }
    // the names in the kernel end after 15 letters
    if comm.len() >= 15 && first.starts_with(comm) {
        first
    } else {
        comm.into()
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum By {
    Name,
    Cpu,
    Mem,
}

pub struct Tasks {
    core: Core<Tasks>,
    tab: usize,
    now: Now,
    past: VecDeque<[f32; 6]>,
    tops: (f64, f64),
    by: By,
    desc: bool,
    find: Entity<Input>,
    open: HashSet<String>,
    picked: Option<(i32, u64)>,
    stop: Arc<AtomicBool>,
    auto: Vec<Value>,
    services: Vec<Value>,
    log: Option<(String, String)>,
    _subs: Vec<Subscription>,
}

impl Drop for Tasks {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed)
    }
}

impl Win for Tasks {
    const TITLE: &'static str = "sonar";
    const ICON: &'static str = "activity";
    fn core(&mut self) -> &mut Core<Self> {
        &mut self.core
    }
    fn key(
        &mut self,
        k: &str,
        m: Modifiers,
        typing: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if m.control && k == "f" || !typing && k == "/" {
            let f = self.find.read(cx).focus.clone();
            w.focus(&f, cx);
            return true;
        }
        if typing {
            return false;
        }
        match k {
            "escape" if self.log.is_some() => self.log = None,
            "1" | "2" | "3" | "4" => self.go(k.parse::<usize>().unwrap() - 1, cx),
            "delete" => {
                if let Some(p) = self.picked.and_then(|p| {
                    self.now
                        .procs
                        .iter()
                        .find(|x| (x.pid, x.start) == p)
                        .cloned()
                }) {
                    self.end(vec![p], m.shift, cx)
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }
}

impl Tasks {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Tasks {
        let find = cx.new(|cx| Input::new("", "find", window, cx));
        let sub = cx.subscribe_in(&find, window, |s, _, e, w, cx| {
            if matches!(e, InputEvent::Cancel | InputEvent::Submit) {
                let f = s.core.focus.clone();
                w.focus(&f, cx)
            }
            cx.notify()
        });
        let (tx, rx) = async_channel::bounded(1);
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        std::thread::spawn(move || {
            let mut m = Meter::default();
            let mut quick = true;
            while !s2.load(Relaxed) {
                if tx.send_blocking(m.read()).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(if std::mem::take(&mut quick) {
                    300
                } else {
                    1500
                }))
            }
        });
        cx.spawn(async move |this, cx| {
            while let Ok(n) = rx.recv().await {
                if this.update(cx, |s, cx| s.take(n, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        Tasks {
            core: Core::new(window, cx),
            tab: 0,
            now: Now::default(),
            past: VecDeque::new(),
            tops: (1e6, 1e6),
            by: By::Cpu,
            desc: true,
            find,
            open: HashSet::new(),
            picked: None,
            stop,
            auto: vec![],
            services: vec![],
            log: None,
            _subs: vec![sub],
        }
    }

    fn take(&mut self, n: Now, cx: &mut Context<Self>) {
        let part = |a: u64, b: u64| a as f32 / b.max(1) as f32;
        // the lines of speed grow with what they have seen
        self.tops = (
            (self.tops.0 * 0.985).max(n.net.0).max(n.net.1).max(1e5),
            (self.tops.1 * 0.985).max(n.disk.0).max(n.disk.1).max(1e6),
        );
        self.past.push_back([
            n.cpu,
            part(n.mem.0, n.mem.1),
            n.net.0 as f32,
            n.net.1 as f32,
            (n.disk.0 + n.disk.1) as f32,
            n.gpu.map_or(0., |g| g.0),
        ]);
        if self.past.len() > 90 {
            self.past.pop_front();
        }
        self.now = n;
        cx.notify();
    }

    fn go(&mut self, i: usize, cx: &mut Context<Self>) {
        self.tab = i;
        self.log = None;
        if i > 1 {
            self.rows(cx)
        }
        cx.notify()
    }
    fn rows(&mut self, cx: &mut Context<Self>) {
        let auto = self.tab == 2;
        later(
            cx,
            move || {
                anchor::read(if auto { "autostart" } else { "services" })
                    .map(|v| v["rows"].as_array().cloned().unwrap_or_default())
            },
            move |s, r, cx| match r {
                Ok(v) => {
                    if auto {
                        s.auto = v
                    } else {
                        s.services = v
                    }
                }
                Err(e) => s.wrong(e, cx),
            },
        );
    }
    fn order(&mut self, o: Value, cx: &mut Context<Self>) {
        later(
            cx,
            move || anchor::order(&o),
            |s, r, cx| {
                if let Err(e) = r {
                    s.wrong(e, cx)
                }
                s.rows(cx)
            },
        );
    }

    /// asks a program to go; hard: it is not asked
    fn end(&mut self, v: Vec<Proc>, hard: bool, cx: &mut Context<Self>) {
        let Some(name) = v.first().map(|p| p.name.clone()) else {
            return;
        };
        let act = move |s: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            let v = v.clone();
            later(
                cx,
                move || {
                    // the number may belong to another one by now
                    let v: Vec<&Proc> = v
                        .iter()
                        .filter(|p| {
                            stat(&text(&format!("/proc/{}/stat", p.pid)))
                                .is_some_and(|s| s.4 == p.start)
                        })
                        .collect();
                    let sig = if hard { libc::SIGKILL } else { libc::SIGTERM };
                    // SAFETY: a signal, to a process that was looked at a moment ago
                    let left: Vec<String> = v
                        .iter()
                        .filter(|p| {
                            p.pid > 1
                                && unsafe { libc::kill(p.pid, sig) } != 0
                                && std::io::Error::last_os_error().raw_os_error()
                                    == Some(libc::EPERM)
                        })
                        .map(|p| p.pid.to_string())
                        .collect();
                    if left.is_empty() {
                        return Ok(String::new());
                    }
                    let mut a = vec!["kill", if hard { "-KILL" } else { "-TERM" }, "--"];
                    a.extend(left.iter().map(String::as_str));
                    told_by("pkexec", &a, "")
                },
                |s, r, cx| {
                    if let Err(e) = r {
                        s.wrong(e, cx)
                    }
                },
            );
            let _ = s;
        };
        self.ask(
            &format!("{} “{name}”?", if hard { "stop at once:" } else { "end" }),
            if hard {
                "What is not saved in it is lost."
            } else {
                "It is asked to close, and may ask about unsaved work."
            },
            if hard { "stop it" } else { "end it" },
            true,
            act,
            cx,
        );
    }

    fn proc_menu(
        &mut self,
        v: Vec<Proc>,
        at: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (a, b, c, d) = (v.clone(), v.clone(), v.clone(), v[0].clone());
        let halted = v[0].state == 'T';
        // SAFETY: a question
        let mine = v.iter().all(|p| p.uid == unsafe { libc::getuid() });
        let mut m = vec![
            MenuItem::act("end", "x", "delete", move |s: &mut Self, _, cx| {
                s.end(a.clone(), false, cx)
            }),
            MenuItem::act(
                "stop at once",
                "player-stop",
                "shift delete",
                move |s: &mut Self, _, cx| s.end(b.clone(), true, cx),
            ),
            MenuItem::Line,
        ];
        if mine {
            m.push(MenuItem::act(
                if halted { "go on" } else { "pause it" },
                if halted {
                    "player-play"
                } else {
                    "player-pause"
                },
                "",
                move |_: &mut Self, _, _| {
                    for p in &c {
                        /* SAFETY: a signal to our own program */
                        unsafe {
                            libc::kill(p.pid, if halted { libc::SIGCONT } else { libc::SIGSTOP })
                        };
                    }
                },
            ))
        }
        let q = d.clone();
        m.push(MenuItem::act(
            "copy the command",
            "copy",
            "",
            move |s: &mut Self, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(q.cmd.clone()));
                s.say("in the clipboard", "copy", cx)
            },
        ));
        m.push(MenuItem::act(
            "show the program in files",
            "folder-open",
            "",
            move |s: &mut Self, _, cx| match std::fs::read_link(format!("/proc/{}/exe", d.pid)) {
                Ok(p) => {
                    if let Err(e) = coral::desktop::show(&p) {
                        s.wrong(e, cx)
                    }
                }
                Err(e) => s.wrong(e.to_string(), cx),
            },
        ));
        self.popup(at, m, w, cx);
    }

    /// a program and its processes as one line
    fn groups(&self, q: &str) -> Vec<(String, Vec<Proc>)> {
        let mut m: HashMap<&str, Vec<Proc>> = HashMap::new();
        for p in &self.now.procs {
            if q.is_empty()
                || p.name.to_lowercase().contains(q)
                || p.cmd.to_lowercase().contains(q)
                || p.pid.to_string() == q
            {
                m.entry(&p.name).or_default().push(p.clone())
            }
        }
        let mut v: Vec<(String, Vec<Proc>)> = m
            .into_iter()
            .map(|(n, mut v)| {
                v.sort_by_key(|p| std::cmp::Reverse(p.mem));
                (n.to_string(), v)
            })
            .collect();
        let (cpu, mem) = (
            |v: &[Proc]| v.iter().map(|p| p.cpu).sum::<f32>(),
            |v: &[Proc]| v.iter().map(|p| p.mem).sum::<u64>(),
        );
        v.sort_by(|a, b| {
            let o = match self.by {
                By::Name => a.0.to_lowercase().cmp(&b.0.to_lowercase()),
                By::Cpu => ((cpu(&a.1) * 1000.) as i64)
                    .cmp(&((cpu(&b.1) * 1000.) as i64))
                    .then(mem(&a.1).cmp(&mem(&b.1))),
                By::Mem => mem(&a.1).cmp(&mem(&b.1)),
            };
            if self.desc { o.reverse() } else { o }.then_with(|| a.0.cmp(&b.0))
        });
        v
    }

    fn list_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let q = self.find.read(cx).text().trim().to_lowercase();
        let mut rows: Vec<(bool, String, Vec<Proc>)> = vec![];
        for (n, v) in self.groups(&q) {
            let open = self.open.contains(&n) && v.len() > 1;
            let kids = v.clone();
            rows.push((false, n, v));
            if open {
                for p in kids {
                    rows.push((true, p.pid.to_string(), vec![p]))
                }
            }
        }
        let head = |id: &'static str, by: By, s: &Self, cx: &mut Context<Self>| {
            let on = s.by == by;
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(4.))
                .cursor_pointer()
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if on { t.accent } else { t.muted })
                .child(id)
                .when(on, |d| {
                    d.child(icon(
                        if s.desc { "chevron-down" } else { "chevron-up" },
                        11.,
                        t.accent,
                    ))
                })
                .on_click(cx.listener(move |s, _, _, cx| {
                    if s.by == by {
                        s.desc = !s.desc
                    } else {
                        s.by = by;
                        s.desc = by != By::Name
                    }
                    cx.notify()
                }))
        };
        let top = div()
            .h(px(30.))
            .flex_none()
            .px(px(26.))
            .flex()
            .items_center()
            .child(div().flex_1().child(head("program", By::Name, self, cx)))
            .child(div().w(px(110.)).flex().justify_end().child(head(
                "processor",
                By::Cpu,
                self,
                cx,
            )))
            .child(
                div()
                    .w(px(110.))
                    .flex()
                    .justify_end()
                    .child(head("memory", By::Mem, self, cx)),
            );
        let (th, n, total) = (t.clone(), rows.len(), self.now.mem.1.max(1));
        let list = uniform_list(
            "programs",
            n,
            cx.processor(move |s, r: std::ops::Range<usize>, _, cx| {
                r.map(|i| {
                    let (kid, name, v) = &rows[i];
                    let t = &th;
                    let (cpu, mem) = (
                        v.iter().map(|p| p.cpu).sum::<f32>(),
                        v.iter().map(|p| p.mem).sum::<u64>(),
                    );
                    let id = (v[0].pid, v[0].start);
                    let on = s.picked == Some(id);
                    let k = key((*kid, name));
                    let many = v.len() > 1;
                    let (n2, v2) = (name.clone(), v.clone());
                    let heat = |x: f32| t.accent.alpha((x * 1.6).clamp(0., 0.55));
                    warmed(div().id(ElementId::Name(format!("{kid}-{name}").into())), k)
                        .w_full()
                        .h(px(38.))
                        .px(px(12.))
                        .child(
                            div()
                                .size_full()
                                .px(px(14.))
                                .rounded(px(11.))
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .bg(if on {
                                    t.accent.alpha(0.22)
                                } else {
                                    faint(t.fg.alpha(0.07), warm(k))
                                })
                                .child(if many {
                                    icon_as(
                                        "chevron-right",
                                        13.,
                                        t.muted,
                                        1.,
                                        glide(
                                            key((k, "open")),
                                            if s.open.contains(name) { 90. } else { 0. },
                                            220.,
                                            0.,
                                        ),
                                    )
                                    .into_any_element()
                                } else {
                                    div()
                                        .w(px(13.))
                                        .ml(px(if *kid { 16. } else { 0. }))
                                        .flex_none()
                                        .into_any_element()
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(
                                            one(if *kid { v[0].cmd.clone() } else { name.clone() })
                                                .when(*kid, |d| {
                                                    d.text_size(px(12.)).text_color(t.muted)
                                                }),
                                        )
                                        .when(many, |d| {
                                            d.child(soft(format!("{}", v.len()), t).flex_none())
                                        })
                                        .when(v[0].state == 'T', |d| d.child(soft("paused", t))),
                                )
                                .child(
                                    div()
                                        .w(px(84.))
                                        .h(px(24.))
                                        .mr(px(16.))
                                        .rounded(px(8.))
                                        .bg(heat(cpu))
                                        .flex()
                                        .items_center()
                                        .justify_end()
                                        .px(px(8.))
                                        .child(format!("{:.1} %", cpu * 100.)),
                                )
                                .child(
                                    div()
                                        .w(px(84.))
                                        .h(px(24.))
                                        .rounded(px(8.))
                                        .bg(heat(mem as f32 / total as f32 * 3.))
                                        .flex()
                                        .items_center()
                                        .justify_end()
                                        .px(px(8.))
                                        .child(size_text(mem)),
                                ),
                        )
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.picked = Some(id);
                            if many && !s.open.remove(&n2) {
                                s.open.insert(n2.clone());
                            }
                            cx.notify()
                        }))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                                s.picked = Some(id);
                                s.proc_menu(v2.clone(), e.position, w, cx)
                            }),
                        )
                        .into_any_element()
                })
                .collect::<Vec<_>>()
            }),
        )
        .flex_1()
        .min_h_0();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(top)
            .child(list)
            .child(
                div()
                    .h(px(34.))
                    .flex_none()
                    .px(px(26.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(soft(format!("{} processes", self.now.procs.len()), t))
                    .child(soft("right click: end, pause, where it is", t)),
            )
            .into_any_element()
    }

    fn load_view(&mut self, t: &Theme) -> AnyElement {
        let n = &self.now;
        let line = |i: usize, top: f32| {
            self.past
                .iter()
                .map(|p| p[i] / top.max(1e-6))
                .collect::<Vec<f32>>()
        };
        let part = |a: u64, b: u64| a as f32 / b.max(1) as f32;
        let box_ = |ico: &str,
                    name: &str,
                    big: String,
                    small: String,
                    c: Hsla,
                    lines: Vec<Vec<f32>>,
                    more: Option<AnyElement>| {
            card(t)
                .flex_1()
                .min_w(px(330.))
                .h(px(210.))
                .overflow_hidden()
                .relative()
                .children(lines.into_iter().enumerate().map(|(i, v)| {
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(112.))
                        .child(graph(v, if i == 0 { c } else { c.alpha(0.5) }))
                }))
                .child(
                    div()
                        .relative()
                        .p(px(16.))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(9.))
                                .child(icon(ico, 17., c))
                                .child(soft(name.to_string(), t)),
                        )
                        .child(bold(big, 25.))
                        .child(soft(small, t))
                        .children(more),
                )
        };
        let cores = div()
            .mt(px(4.))
            .h(px(24.))
            .flex()
            .items_end()
            .gap(px(3.))
            .children(n.cores.iter().enumerate().map(|(i, c)| {
                div()
                    .w(px(9.))
                    .h(px(3. + 21. * glide(key(("core", i)), *c, 500., 0.)))
                    .rounded(px(3.))
                    .bg(t.accent.alpha(0.35 + 0.65 * c))
            }))
            .into_any_element();
        let mut v = vec![
            box_(
                "cpu",
                "processor",
                format!("{:.0} %", n.cpu * 100.),
                if n.heat > 0. {
                    format!("{:.0}°, {} threads", n.heat, n.cores.len())
                } else {
                    format!("{} threads", n.cores.len())
                },
                t.accent,
                vec![line(0, 1.)],
                Some(cores),
            ),
            box_(
                "database",
                "memory",
                size_text(n.mem.0),
                format!("of {}, swap {}", size_text(n.mem.1), size_text(n.swap.0)),
                t.hue(270.),
                vec![line(1, 1.)],
                None,
            ),
        ];
        if let Some(g) = n.gpu {
            v.push(box_(
                "device-desktop-analytics",
                "graphics card",
                format!("{:.0} %", g.0 * 100.),
                format!(
                    "{} of {}{}",
                    size_text(g.1),
                    size_text(g.2),
                    if g.3 > 0. {
                        format!(", {:.0}°", g.3)
                    } else {
                        String::new()
                    }
                ),
                t.hue(140.),
                vec![line(5, 1.)],
                Some(
                    div()
                        .pt(px(6.))
                        .w(px(150.))
                        .child(meter("vram", part(g.1, g.2), t.hue(140.), t))
                        .into_any_element(),
                ),
            ))
        }
        v.push(box_(
            "network",
            "network",
            format!("↓ {}/s", size_text(n.net.0 as u64)),
            format!("↑ {}/s", size_text(n.net.1 as u64)),
            t.hue(214.),
            vec![line(2, self.tops.0 as f32), line(3, self.tops.0 as f32)],
            None,
        ));
        v.push(box_(
            "device-floppy",
            "disks",
            format!("{}/s", size_text((n.disk.0 + n.disk.1) as u64)),
            format!(
                "read {}/s, write {}/s",
                size_text(n.disk.0 as u64),
                size_text(n.disk.1 as u64)
            ),
            t.hue(26.),
            vec![line(4, self.tops.1 as f32)],
            None,
        ));
        div()
            .id("load")
            .size_full()
            .overflow_y_scroll()
            .px(px(18.))
            .pb(px(18.))
            .child(div().flex().flex_wrap().gap(px(12.)).children(v))
            .into_any_element()
    }

    fn rows_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let q = self.find.read(cx).text().trim().to_lowercase();
        let auto = self.tab == 2;
        let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
        let (a, b) = if auto {
            ("name", "detail")
        } else {
            ("unit", "about")
        };
        let v: Vec<Value> = if auto { &self.auto } else { &self.services }
            .iter()
            .filter(|r| {
                q.is_empty()
                    || s(r, a).to_lowercase().contains(&q)
                    || s(r, b).to_lowercase().contains(&q)
            })
            .cloned()
            .collect();
        let (th, n) = (t.clone(), v.len());
        if n == 0 {
            return div()
                .p(px(26.))
                .child(soft(
                    if q.is_empty() {
                        "looking…"
                    } else {
                        "nothing like that"
                    },
                    t,
                ))
                .into_any_element();
        }
        let rows = cx.processor(move |_, r: std::ops::Range<usize>, _, cx| {
            r.map(|i| Self::unit_row(&v[i], auto, &th, cx))
                .collect::<Vec<_>>()
        });
        uniform_list("rows", n, rows).size_full().into_any_element()
    }

    /// a program that starts by itself, or a service
    fn unit_row(r: &Value, auto: bool, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
        let (a, b) = if auto {
            ("name", "detail")
        } else {
            ("unit", "about")
        };
        let (id, on, hold, can) = (
            s(r, "id"),
            r["on"] == true,
            r["hold"] == true,
            auto || r["can"] == true,
        );
        let state = s(r, "state");
        let runs = state == "active";
        let c = if auto {
            t.accent
        } else if state == "failed" {
            t.danger
        } else if runs {
            t.hue(140.)
        } else {
            t.muted.alpha(0.5)
        };
        let (i1, i2, i3, unit, user) = (
            id.clone(),
            id.clone(),
            id.clone(),
            s(r, "unit"),
            s(r, "scope") == "user",
        );
        let words = div()
            .flex_1()
            .min_w_0()
            .child(one(s(r, a)))
            .child(one(s(r, b)).text_size(px(11.5)).text_color(t.muted));
        let log = round(
            SharedString::from(format!("log-{id}")),
            "notes",
            30.,
            false,
            t,
        )
        .on_click(cx.listener(move |_, _, _, cx| {
            let (u, n) = (unit.clone(), unit.clone());
            let ask = move || {
                let mut a = vec!["-n", "60", "--no-pager", "-o", "cat", "-u", &u];
                if user {
                    a.insert(0, "--user")
                }
                told_by("journalctl", &a, "")
            };
            later(cx, ask, move |s, r, cx| match r {
                Ok(t) => s.log = Some((n, t)),
                Err(e) => s.wrong(e, cx),
            })
        }));
        let run = round(
            SharedString::from(format!("run-{id}")),
            if runs { "player-stop" } else { "player-play" },
            30.,
            false,
            t,
        )
        .on_click(cx.listener(move |s, _, _, cx| {
            s.order(
                json!({ "do": "service", "id": i1, "act": if runs { "stop" } else { "start" } }),
                cx,
            )
        }));
        let again = round(
            SharedString::from(format!("again-{id}")),
            "refresh",
            30.,
            false,
            t,
        )
        .on_click(cx.listener(move |s, _, _, cx| {
            s.order(json!({ "do": "service", "id": i2, "act": "restart" }), cx)
        }));
        let set = switch(SharedString::from(format!("on-{id}")), on, t)
            .on_click(cx.listener(move |s, _, _, cx| {
            let o = if auto {
                json!({ "do": "start-set", "id": i3, "on": !on })
            } else {
                json!({ "do": "service", "id": i3, "act": if on { "disable" } else { "enable" } })
            };
            s.order(o, cx)
        }));
        let line = div()
            .size_full()
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(12.))
            .border_b_1()
            .border_color(t.line)
            .child(div().size(px(9.)).flex_none().rounded_full().bg(c))
            .child(words)
            .when(!auto, |d| {
                d.child(log)
                    .when(!hold, |d| d.child(run).when(runs, |d| d.child(again)))
            })
            .when(can && !(hold && on), |d| d.child(set));
        div()
            .w_full()
            .h(px(56.))
            .px(px(14.))
            .child(line)
            .into_any_element()
    }
}

impl Render for Tasks {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = begin(self, window, cx);
        let main = match self.tab {
            0 => self.list_view(&t, cx),
            1 => self.load_view(&t),
            _ => self.rows_view(&t, cx),
        };
        let log = self.log.clone().map(|(n, x)| {
            div()
                .absolute()
                .size_full()
                .p(px(20.))
                .occlude()
                .bg(t.bg.alpha(0.5))
                .child(rise(
                    "log",
                    sheet(&t)
                        .size_full()
                        .p(px(16.))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(bold(n, 14.))
                                .child(round("log-x", "x", 28., false, &t).on_click(cx.listener(
                                    |s, _, _, cx| {
                                        s.log = None;
                                        cx.notify()
                                    },
                                ))),
                        )
                        .child(
                            div()
                                .id("log-text")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .font_family(coral::theme::mono_font())
                                .text_size(px(11.5))
                                .children(x.lines().rev().map(|l| div().child(l.to_string()))),
                        ),
                    300,
                    &t,
                ))
        });
        let head = Header::Tabs {
            left: vec![],
            tabs: tabs(
                "tab",
                &["programs", "load", "autostart", "services"],
                self.tab,
                88.,
                &t,
                cx,
                |s, i, _, cx| s.go(i, cx),
            ),
            right: vec![
                div()
                    .w(px(170.))
                    .when(self.tab == 1, |d| d.opacity(0.))
                    .child(
                        field(&t)
                            .h(px(34.))
                            .child(icon("search", 15., t.muted))
                            .child(self.find.clone()),
                    )
                    .into_any_element(),
            ],
        };
        frame(
            self,
            Self::TITLE,
            head,
            div().size_full().relative().child(main).children(log),
            window,
            &t,
            cx,
        )
    }
}

#[cfg(test)]
impl Tasks {
    pub fn has(&self, name: &str) -> Option<(i32, u64)> {
        self.now
            .procs
            .iter()
            .find(|p| p.name == name)
            .map(|p| (p.pid, p.start))
    }
    pub fn pick(&mut self, p: Option<(i32, u64)>) {
        self.picked = p
    }
    pub fn full(&self) -> bool {
        self.past.len() > 2 && self.now.mem.0 > 0 && !self.now.cores.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    #[test]
    fn lines_of_the_kernel() {
        let s = stat("12 (a (b) c) S 1 2 3 4 5 6 7 8 9 10 100 23 0 0 20 0 1 0 555 1 2").unwrap();
        assert_eq!(
            (s.0, s.1.as_str(), s.2, s.3, s.4),
            (12, "a (b) c", 'S', 123, 555)
        );
        assert_eq!(
            called("python3", "/usr/bin/python3 -I /opt/x/fish.py run"),
            "fish.py"
        );
        assert_eq!(
            called("a-very-long-nam", "/opt/a-very-long-name --x"),
            "a-very-long-name"
        );
        assert_eq!(called("bash", "bash"), "bash");
    }
}
