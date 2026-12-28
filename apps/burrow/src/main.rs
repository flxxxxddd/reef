//! Burrow: the file manager, and its open and save dialogs
mod apps;
mod archive;
mod bus;
mod clip;
mod cmd;
mod dialogs;
mod files;
mod ops;
mod picker;
mod places;
mod preview;
mod quick;
mod search;
mod settings;
mod view;
#[cfg(test)]
mod walk;

use std::path::PathBuf;
use std::time::Duration;

use coral::{app, input, kit, model, motion, theme, thumbs};
use gpui::*;

use bus::Msg;
use files::{Conf, Files, Mem, Place, set_mem};
use picker::{Picker, Want};

const HELP: &str =
    "reef-burrow [FOLDER or FILE...]   a window; the running program opens it when there is one
reef-burrow --select FILE...      the folder of the files, with them chosen
reef-burrow --daemon              wait for others: folders, \"show in the folder\", the file dialogs
keys: f1 in the window";

pub fn open_window(at: Vec<Place>, select: Vec<PathBuf>, picker: Option<Picker>, cx: &mut App) {
    open(at, select, picker, None, vec![], cx)
}

struct Dialogs(std::collections::HashMap<String, AnyWindowHandle>);
impl Global for Dialogs {}

fn open(
    at: Vec<Place>,
    select: Vec<PathBuf>,
    picker: Option<Picker>,
    handle: Option<String>,
    far: Vec<PathBuf>,
    cx: &mut App,
) {
    let dialog = picker.is_some();
    let m = &cx.global::<Mem>().0;
    let (w, h) = if dialog {
        m.dialog_size.unwrap_or((900., 600.))
    } else {
        m.size.unwrap_or((1120., 720.))
    };
    let o = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Point::default(),
            size: size(px(w), px(h)),
        })),
        titlebar: None,
        app_id: Some(app::id(if dialog { "burrow.dialog" } else { "burrow" })),
        window_background: WindowBackgroundAppearance::Transparent,
        window_decorations: Some(WindowDecorations::Server),
        window_min_size: Some(size(px(420.), px(320.))),
        ..Default::default()
    };
    let t = cx.open_window(o, move |w, cx| {
        let v = cx.new(|cx| {
            let mut f = Files::new(at, select, picker, w, cx);
            f.pick_begin(w, cx);
            for a in far {
                f.connect(
                    a.display().to_string(),
                    String::new(),
                    String::new(),
                    false,
                    w,
                    cx,
                )
            }
            f
        });
        w.on_window_should_close(cx, move |w, cx| {
            let s = w.viewport_size();
            let s = (f32::from(s.width), f32::from(s.height));
            set_mem(cx, |m| {
                if dialog {
                    m.dialog_size = Some(s)
                } else {
                    m.size = Some(s)
                }
            });
            true
        });
        v
    });
    cx.spawn(async move |cx| match t.await {
        Ok(w) => {
            if let Some(h) = handle {
                cx.update(|cx| {
                    cx.default_global_dialogs().0.insert(h, w.into());
                })
            }
        }
        Err(e) => eprintln!("no window: {e}"),
    })
    .detach();
}

trait Shelf {
    fn default_global_dialogs(&mut self) -> &mut Dialogs;
}
impl Shelf for App {
    fn default_global_dialogs(&mut self) -> &mut Dialogs {
        self.global_mut::<Dialogs>()
    }
}

fn hear(m: Msg, cx: &mut App) {
    match m {
        Msg::Open { dirs, select } => {
            let (far, dirs): (Vec<PathBuf>, Vec<PathBuf>) = dirs
                .into_iter()
                .partition(|d| d.to_str().is_some_and(|d| d.contains("://")));
            let mut at: Vec<Place> = dirs
                .into_iter()
                .map(|d| {
                    if d.starts_with("trash:") {
                        Place::Trash
                    } else if d.starts_with("recent:") {
                        Place::Recent
                    } else if d.is_file() {
                        Place::Archive {
                            file: d,
                            inner: String::new(),
                        }
                    } else {
                        Place::Dir(d)
                    }
                })
                .collect();
            if at.is_empty() && !far.is_empty() {
                at.push(Place::Dir(model::home()))
            }
            if at.is_empty()
                && let Some(d) = select.first().and_then(|p| p.parent())
            {
                at.push(Place::Dir(d.into()))
            }
            if at.is_empty() {
                let m = &cx.global::<Mem>().0;
                at = if files::conf(cx).restore_tabs {
                    m.tabs
                        .iter()
                        .filter(|d| d.is_dir())
                        .cloned()
                        .map(Place::Dir)
                        .collect()
                } else {
                    vec![]
                };
                if at.is_empty() {
                    at.push(Place::Dir(model::home()))
                }
            }
            open(at, select, None, None, far, cx);
        }
        Msg::Props(v) => {
            let Some(d) = v.first().and_then(|p| p.parent()).map(PathBuf::from) else {
                return;
            };
            open_window(vec![Place::Dir(d)], v, None, cx);
        }
        Msg::Pick(a) => {
            let last = cx.global::<Mem>().0.dialog_dir.get(&a.app).cloned();
            let dir = a
                .dir
                .clone()
                .or(last)
                .filter(|d| d.is_dir())
                .or_else(|| settings::user_dir("DOWNLOAD").filter(|d| d.is_dir()))
                .unwrap_or_else(model::home);
            let select = if let Want::Save { name } = &a.want {
                let p = dir.join(name);
                if p.is_file() { vec![p] } else { vec![] }
            } else {
                vec![]
            };
            let reply = a.reply.clone();
            let p = Picker {
                title: if a.title.is_empty() {
                    "choose a file".into()
                } else {
                    a.title.clone()
                },
                ok: a.ok.clone(),
                want: a.want.clone(),
                filters: a.filters.clone(),
                filter: a.filter,
                choices: a.choices.clone(),
                app: a.app.clone(),
                name: None,
                reply: Some(Box::new(move |r| {
                    reply.try_send(r).ok();
                })),
            };
            open(
                vec![Place::Dir(dir)],
                select,
                Some(p),
                Some(a.handle.clone()),
                vec![],
                cx,
            );
        }
        Msg::Close(h) => {
            if let Some(w) = cx.default_global_dialogs().0.remove(&h) {
                w.update(cx, |_, w, _| w.remove_window()).ok();
            }
        }
    }
}

const EGL: &str = "__EGL_VENDOR_LIBRARY_FILENAMES";
/// whether it was set here, and is not for the programs we start
static LEAN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// gpui looks at opengl too before it takes vulkan, and that loads the drivers of every maker: mesa brings llvm along,
/// 30 MB for nothing on a computer where only nvidia has vulkan
fn lean() {
    let ours = "/usr/share/glvnd/egl_vendor.d/10_nvidia.json";
    let icds: Vec<_> = ["/usr/share/vulkan/icd.d", "/etc/vulkan/icd.d"]
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let nvidia = std::path::Path::new("/proc/driver/nvidia/version").exists()
        && !icds.is_empty()
        && icds.iter().all(|n| n.starts_with("nvidia"));
    if !nvidia || std::env::var_os(EGL).is_some() || !std::path::Path::new(ours).exists() {
        return;
    }
    // SAFETY: the first thing that main does, there are no other threads yet
    unsafe { std::env::set_var(EGL, ours) };
    LEAN.store(true, std::sync::atomic::Ordering::Relaxed);
}

fn main() {
    lean();
    let mut args = app::args(HELP);
    let mut flag = |n: &str| {
        let had = args.iter().any(|a| a == n);
        args.retain(|a| a != n);
        had
    };
    let (daemon, select) = (flag("--daemon"), flag("--select"));
    // a path from here means something else in the other process
    let args: Vec<String> = args
        .into_iter()
        .filter(|a| !a.is_empty() && !a.starts_with("--"))
        .map(|a| {
            if bus::other(std::path::Path::new(&a)) || a.starts_with('/') || a.starts_with('~') {
                a
            } else {
                std::env::current_dir()
                    .unwrap_or_default()
                    .join(a)
                    .display()
                    .to_string()
            }
        })
        .collect();
    if !daemon && bus::pass(&args, select) {
        return;
    }
    coral::store::adopt(
        &settings::config_home().join("shell-files/settings.json"),
        &settings::settings_file(),
    );
    coral::store::adopt(
        &settings::state_home().join("shell-files/memory.json"),
        &settings::memory_file(),
    );
    let (tx, rx) = async_channel::unbounded();
    let conn = bus::begin(tx.clone());
    if conn.is_none() && daemon {
        eprintln!("it runs already, or there is no bus");
        return;
    }
    if !daemon {
        tx.try_send(bus::sort(
            args.iter()
                .map(|a| model::from_uri(a).unwrap_or_else(|| model::expand(a)))
                .collect(),
            select,
        ))
        .ok();
    }

    gpui_platform::application()
        .with_assets(kit::Assets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            coral::begin(cx);
            let s = settings::read::<settings::Settings>(&settings::settings_file()).fresh();
            motion::wear(s.style());
            cx.set_global(Conf(s));
            cx.set_global(Mem(settings::read(&settings::memory_file())));
            cx.set_global(Dialogs(Default::default()));
            cx.spawn(async move |cx| {
                let _c = conn;
                while let Ok(m) = rx.recv().await {
                    cx.update(|cx| hear(m, cx))
                }
            })
            .detach();
            if daemon {
                // nobody looks: the small pictures are on the disk as well, and what malloc keeps goes back to the system
                cx.on_window_closed(|cx, _| {
                    if cx.windows().is_empty() {
                        thumbs::Thumbs::clear(cx);
                        cx.spawn(async move |cx| {
                            cx.background_executor().timer(Duration::from_secs(2)).await;
                            // SAFETY: a plain call into libc
                            unsafe { libc::malloc_trim(0) };
                        })
                        .detach();
                    }
                })
                .detach();
            } else {
                // the last window closed: what is being copied is finished first
                cx.on_window_closed(|cx, _| {
                    if cx.windows().is_empty() {
                        cx.spawn(async move |cx| {
                            loop {
                                if ops::engine().jobs.lock().unwrap().is_empty() {
                                    cx.update(|cx| {
                                        if cx.windows().is_empty() {
                                            cx.quit()
                                        }
                                    });
                                    return;
                                }
                                cx.background_executor()
                                    .timer(Duration::from_millis(200))
                                    .await;
                            }
                        })
                        .detach()
                    }
                })
                .detach();
            }
        });
}
