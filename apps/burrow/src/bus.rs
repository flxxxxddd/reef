//! what other programs ask of us, over dbus: folders, "show in the folder", the file dialogs of the portal
use std::collections::HashMap;
use std::path::PathBuf;

use zbus::interface;
use zbus::object_server::SignalEmitter;
use zbus::{ObjectPath, OwnedVariant, Variant};

use crate::model::{expand, from_uri, uri};
use crate::picker::{Answer, Choice, Filter, Want};

pub const NAME: &str = "cloud.cyka.reef.Burrow";
pub const PORTAL: &str = "org.freedesktop.impl.portal.desktop.reef";

pub struct Ask {
    pub handle: String,
    pub app: String,
    pub title: String,
    pub ok: String,
    pub want: Want,
    pub filters: Vec<Filter>,
    pub filter: usize,
    pub choices: Vec<Choice>,
    pub dir: Option<PathBuf>,
    pub reply: async_channel::Sender<Option<Answer>>,
}

pub enum Msg {
    Open {
        dirs: Vec<PathBuf>,
        select: Vec<PathBuf>,
    },
    Props(Vec<PathBuf>),
    Pick(Box<Ask>),
    Close(String),
}

type Tx = async_channel::Sender<Msg>;

fn path(t: &str) -> PathBuf {
    from_uri(t).unwrap_or_else(|| expand(t))
}

/// "trash:/", "smb://server/…": not a folder on a disk
pub fn other(p: &std::path::Path) -> bool {
    p.to_str()
        .is_some_and(|t| t.starts_with("trash:") || t.starts_with("recent:") || t.contains("://"))
}

/// folders to open, and files to be shown in theirs
pub fn sort(v: Vec<PathBuf>, select: bool) -> Msg {
    let (mut dirs, mut files) = (vec![], vec![]);
    for p in v {
        if other(&p) || !select && (p.is_dir() || p.is_file() && crate::archive::browses(&p)) {
            dirs.push(p)
        } else if p.exists() {
            files.push(p)
        }
    }
    Msg::Open {
        dirs,
        select: files,
    }
}

struct Main(Tx);

#[interface(name = "cloud.cyka.reef.Burrow")]
impl Main {
    async fn open(&self, paths: Vec<String>, select: bool) {
        self.0
            .send(sort(paths.iter().map(|p| path(p)).collect(), select))
            .await
            .ok();
    }
}

struct Manager(Tx);

#[interface(name = "org.freedesktop.FileManager1")]
impl Manager {
    async fn show_folders(&self, uris: Vec<String>, _id: String) {
        self.0
            .send(sort(uris.iter().map(|p| path(p)).collect(), false))
            .await
            .ok();
    }
    async fn show_items(&self, uris: Vec<String>, _id: String) {
        self.0
            .send(sort(uris.iter().map(|p| path(p)).collect(), true))
            .await
            .ok();
    }
    async fn show_item_properties(&self, uris: Vec<String>, _id: String) {
        self.0
            .send(Msg::Props(uris.iter().map(|p| path(p)).collect()))
            .await
            .ok();
    }
}

struct Request(Tx, String);

#[interface(name = "org.freedesktop.impl.portal.Request")]
impl Request {
    async fn close(&self, #[zbus(signal_emitter)] _e: SignalEmitter<'_>) {
        self.0.send(Msg::Close(self.1.clone())).await.ok();
    }
}

struct Chooser(Tx);

type Options = HashMap<String, OwnedVariant>;
type RawFilter = (String, Vec<(u32, String)>);
type RawChoice = (String, String, Vec<(String, String)>, String);

fn get<T: TryFrom<OwnedVariant>>(o: &Options, k: &str) -> Option<T> {
    o.get(k)?.try_clone().ok()?.try_into().ok()
}

/// paths in the portal are bytes with a zero at the end
fn bytes(o: &Options, k: &str) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut b: Vec<u8> = get(o, k)?;
    while b.last() == Some(&0) {
        b.pop();
    }
    (!b.is_empty()).then(|| std::ffi::OsString::from_vec(b).into())
}

fn tidy(f: RawFilter) -> Filter {
    let mut x = Filter {
        name: f.0,
        globs: vec![],
        mimes: vec![],
    };
    for (k, v) in f.1 {
        if k == 0 {
            x.globs.push(v)
        } else {
            x.mimes.push(v)
        }
    }
    x
}

impl Chooser {
    #[allow(clippy::too_many_arguments)]
    async fn ask(
        &self,
        server: &zbus::ObjectServer,
        handle: ObjectPath<'_>,
        app: String,
        title: String,
        o: Options,
        want: Want,
        ok: &str,
    ) -> (u32, HashMap<String, OwnedVariant>) {
        let raw: Vec<RawFilter> = get(&o, "filters").unwrap_or_default();
        let now: Option<RawFilter> = get(&o, "current_filter");
        let mut filters: Vec<Filter> = raw.into_iter().map(tidy).collect();
        let mut filter = 0;
        if let Some(n) = now.map(tidy) {
            filter = filters.iter().position(|f| *f == n).unwrap_or_else(|| {
                filters.push(n);
                filters.len() - 1
            })
        }
        let choices: Vec<RawChoice> = get(&o, "choices").unwrap_or_default();
        let choices = choices
            .into_iter()
            .map(|(id, label, options, v)| Choice {
                value: if v.is_empty() {
                    options
                        .first()
                        .map(|o| o.0.clone())
                        .unwrap_or("false".into())
                } else {
                    v
                },
                id,
                label,
                options,
            })
            .collect();
        // "_Open": the line under a letter is of other times
        let ok = get::<String>(&o, "accept_label")
            .map(|l| l.replace('_', ""))
            .filter(|l| !l.is_empty())
            .unwrap_or(ok.into())
            .to_lowercase();
        let mut dir = bytes(&o, "current_folder");
        let mut want = want;
        if let Some(f) = bytes(&o, "current_file") {
            if let Want::Save { name } = &mut want
                && let Some(n) = f.file_name()
            {
                *name = n.to_string_lossy().into_owned()
            }
            dir = f.parent().map(Into::into).or(dir)
        }
        let (tx, rx) = async_channel::bounded(1);
        let h = handle.to_string();
        server
            .at(&handle, Request(self.0.clone(), h.clone()))
            .await
            .ok();
        let sent = self
            .0
            .send(Msg::Pick(Box::new(Ask {
                handle: h,
                app,
                title,
                ok,
                want,
                filters,
                filter,
                choices,
                dir,
                reply: tx,
            })))
            .await;
        let r = if sent.is_ok() {
            rx.recv().await.ok().flatten()
        } else {
            None
        };
        server.remove::<Request, _>(&handle).await.ok();
        let Some(a) = r else {
            return (1, HashMap::new());
        };
        let mut m = HashMap::new();
        let v = |x: Variant| x.try_to_owned().ok();
        m.extend(
            v(Variant::from(
                a.paths.iter().map(|p| uri(p)).collect::<Vec<_>>(),
            ))
            .map(|v| ("uris".to_string(), v)),
        );
        m.extend(v(Variant::from(a.choices)).map(|v| ("choices".to_string(), v)));
        if let Some(f) = a.filter {
            let raw: RawFilter = (
                f.name,
                f.globs
                    .into_iter()
                    .map(|g| (0, g))
                    .chain(f.mimes.into_iter().map(|g| (1, g)))
                    .collect(),
            );
            m.extend(v(Variant::from(raw)).map(|v| ("current_filter".to_string(), v)))
        }
        m.extend(v(Variant::from(true)).map(|v| ("writable".to_string(), v)));
        (0, m)
    }
}

#[interface(name = "org.freedesktop.impl.portal.FileChooser")]
impl Chooser {
    async fn open_file(
        &self,
        #[zbus(object_server)] s: &zbus::ObjectServer,
        handle: ObjectPath<'_>,
        app: String,
        _parent: String,
        title: String,
        options: Options,
    ) -> (u32, HashMap<String, OwnedVariant>) {
        let many = get(&options, "multiple").unwrap_or(false);
        let folder = get(&options, "directory").unwrap_or(false);
        self.ask(
            s,
            handle,
            app,
            title,
            options,
            if folder {
                Want::Folder { many }
            } else {
                Want::Open { many }
            },
            if folder { "choose" } else { "open" },
        )
        .await
    }
    async fn save_file(
        &self,
        #[zbus(object_server)] s: &zbus::ObjectServer,
        handle: ObjectPath<'_>,
        app: String,
        _parent: String,
        title: String,
        options: Options,
    ) -> (u32, HashMap<String, OwnedVariant>) {
        let name = get(&options, "current_name").unwrap_or_default();
        self.ask(s, handle, app, title, options, Want::Save { name }, "save")
            .await
    }
    async fn save_files(
        &self,
        #[zbus(object_server)] s: &zbus::ObjectServer,
        handle: ObjectPath<'_>,
        app: String,
        _parent: String,
        title: String,
        options: Options,
    ) -> (u32, HashMap<String, OwnedVariant>) {
        use std::os::unix::ffi::OsStringExt;
        let names: Vec<Vec<u8>> = get(&options, "files").unwrap_or_default();
        let names = names
            .into_iter()
            .map(|mut b| {
                while b.last() == Some(&0) {
                    b.pop();
                }
                std::ffi::OsString::from_vec(b).into()
            })
            .collect();
        self.ask(
            s,
            handle,
            app,
            title,
            options,
            Want::SaveMany { names },
            "save here",
        )
        .await
    }
}

/// a window of the program that already runs; false when there is none
pub fn pass(paths: &[String], select: bool) -> bool {
    futures::executor::block_on(async {
        let c = zbus::Connection::session().await.ok()?;
        let d = zbus::fdo::DBusProxy::new(&c).await.ok()?;
        // a service that sleeps is woken by the call itself
        let known = d
            .name_has_owner(NAME.try_into().unwrap())
            .await
            .unwrap_or(false)
            || d.list_activatable_names()
                .await
                .is_ok_and(|v| v.iter().any(|n| n.as_str() == NAME));
        if !known {
            return None;
        }
        c.call_method(
            Some(NAME),
            "/cloud/cyka/reef/Burrow",
            Some(NAME),
            "Open",
            &(paths, select),
        )
        .await
        .ok()
    })
    .is_some()
}

/// our names on the bus; the connection has to be kept
pub fn begin(tx: Tx) -> Option<zbus::Connection> {
    futures::executor::block_on(async {
        let c = zbus::connection::Builder::session()
            .serve_at("/cloud/cyka/reef/Burrow", Main(tx.clone()))
            .serve_at("/org/freedesktop/FileManager1", Manager(tx.clone()))
            .serve_at("/org/freedesktop/portal/desktop", Chooser(tx))
            .build()
            .await
            .ok()?;
        use zbus::fdo::RequestNameFlags as F;
        if zbus::fdo::DBusProxy::new(&c)
            .await
            .ok()?
            .name_has_owner(NAME.try_into().unwrap())
            .await
            .unwrap_or(false)
        {
            return None;
        }
        // another manager may hold these: it is not a reason to stay away. ours is the last: who waits for it finds all of them
        c.request_name_with_flags("org.freedesktop.FileManager1", F::DO_NOT_QUEUE)
            .await
            .ok();
        c.request_name_with_flags(PORTAL, F::DO_NOT_QUEUE)
            .await
            .ok();
        c.request_name_with_flags(NAME, F::DO_NOT_QUEUE)
            .await
            .ok()?;
        Some(c)
    })
}
