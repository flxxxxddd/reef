//! one player for all: a second start gives its files to the first. The desktop and the keys of the keyboard talk to it by mpris
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use zbus::object_server::SignalEmitter;
use zbus::{ObjectPath, OwnedVariant, Variant, interface};

pub const NAME: &str = "cloud.cyka.reef.Siren";
const MPRIS: &str = "org.mpris.MediaPlayer2.reef_siren";
const AT: &str = "/org/mpris/MediaPlayer2";

pub enum Msg {
    Open(Vec<String>),
    Raise,
    Quit,
    Play(bool),
    Toggle,
    Stop,
    Next,
    Prev,
    By(f64),
    To(f64),
    Repeat(u8),
    Shuffle(bool),
    Rate(f64),
    Volume(f64),
}

/// what the others may know
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Told {
    pub there: bool,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub art: String,
    pub url: String,
    pub secs: f64,
    pub volume: f64,
    pub rate: f64,
    pub repeat: u8,
    pub shuffle: bool,
    pub next: bool,
    pub prev: bool,
    pub seekable: bool,
    /// the screen may not go dark
    pub awake: bool,
    pub jumps: u64,
}

/// microseconds, asked for much more often than anything else
pub static NOW: AtomicI64 = AtomicI64::new(0);

type Tx = async_channel::Sender<Msg>;
type Shared = Arc<Mutex<Told>>;

struct Main(Tx);
#[interface(name = "cloud.cyka.reef.Siren")]
impl Main {
    async fn open(&self, what: Vec<String>) {
        self.0
            .send(if what.is_empty() {
                Msg::Raise
            } else {
                Msg::Open(what)
            })
            .await
            .ok();
    }
}

struct Root(Tx);
#[interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    async fn raise(&self) {
        self.0.send(Msg::Raise).await.ok();
    }
    async fn quit(&self) {
        self.0.send(Msg::Quit).await.ok();
    }
    #[zbus(property)]
    fn can_quit(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn identity(&self) -> String {
        "Siren".into()
    }
    #[zbus(property)]
    fn desktop_entry(&self) -> String {
        coral::app::id("siren")
    }
    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        ["file", "http", "https"].map(String::from).into()
    }
    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        vec![]
    }
}

struct Player(Tx, Shared);
impl Player {
    fn t(&self) -> Told {
        self.1.lock().unwrap().clone()
    }
}
#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    async fn next(&self) {
        self.0.send(Msg::Next).await.ok();
    }
    async fn previous(&self) {
        self.0.send(Msg::Prev).await.ok();
    }
    async fn pause(&self) {
        self.0.send(Msg::Play(false)).await.ok();
    }
    async fn play(&self) {
        self.0.send(Msg::Play(true)).await.ok();
    }
    async fn play_pause(&self) {
        self.0.send(Msg::Toggle).await.ok();
    }
    async fn stop(&self) {
        self.0.send(Msg::Stop).await.ok();
    }
    async fn seek(&self, offset: i64) {
        self.0.send(Msg::By(offset as f64 / 1e6)).await.ok();
    }
    async fn set_position(&self, _track: ObjectPath<'_>, position: i64) {
        self.0.send(Msg::To(position as f64 / 1e6)).await.ok();
    }
    async fn open_uri(&self, uri: String) {
        self.0.send(Msg::Open(vec![uri])).await.ok();
    }
    #[zbus(signal)]
    async fn seeked(e: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;
    #[zbus(property)]
    fn playback_status(&self) -> String {
        let t = self.t();
        if !t.there {
            "Stopped"
        } else if t.playing {
            "Playing"
        } else {
            "Paused"
        }
        .into()
    }
    #[zbus(property)]
    fn loop_status(&self) -> String {
        ["None", "Playlist", "Track"][self.t().repeat.min(2) as usize].into()
    }
    #[zbus(property)]
    async fn set_loop_status(&self, v: String) {
        self.0
            .send(Msg::Repeat(match v.as_str() {
                "Playlist" => 1,
                "Track" => 2,
                _ => 0,
            }))
            .await
            .ok();
    }
    #[zbus(property)]
    fn rate(&self) -> f64 {
        self.t().rate
    }
    #[zbus(property)]
    async fn set_rate(&self, v: f64) {
        self.0.send(Msg::Rate(v)).await.ok();
    }
    #[zbus(property)]
    fn shuffle(&self) -> bool {
        self.t().shuffle
    }
    #[zbus(property)]
    async fn set_shuffle(&self, v: bool) {
        self.0.send(Msg::Shuffle(v)).await.ok();
    }
    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.t().volume
    }
    #[zbus(property)]
    async fn set_volume(&self, v: f64) {
        self.0.send(Msg::Volume(v)).await.ok();
    }
    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedVariant> {
        let t = self.t();
        let mut m = HashMap::new();
        if !t.there {
            return m;
        }
        let mut put = |k: &str, v: Variant| {
            if let Ok(v) = v.try_to_owned() {
                m.insert(k.to_string(), v);
            }
        };
        put(
            "mpris:trackid",
            Variant::from(
                ObjectPath::try_from(format!(
                    "/cloud/cyka/reef/Siren/{}",
                    t.url
                        .bytes()
                        .fold(7u64, |h, b| h.wrapping_mul(31).wrapping_add(b as u64))
                ))
                .unwrap(),
            ),
        );
        put("xesam:title", Variant::from(t.title));
        put("xesam:url", Variant::from(t.url));
        if t.secs > 0. {
            put("mpris:length", Variant::from((t.secs * 1e6) as i64))
        }
        if !t.artist.is_empty() {
            put("xesam:artist", Variant::from(vec![t.artist]))
        }
        if !t.album.is_empty() {
            put("xesam:album", Variant::from(t.album))
        }
        if !t.art.is_empty() {
            put("mpris:artUrl", Variant::from(t.art))
        }
        m
    }
    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        NOW.load(Relaxed)
    }
    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        0.25
    }
    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        4.
    }
    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        self.t().next
    }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        self.t().prev
    }
    #[zbus(property)]
    fn can_play(&self) -> bool {
        self.t().there
    }
    #[zbus(property)]
    fn can_pause(&self) -> bool {
        self.t().there
    }
    #[zbus(property)]
    fn can_seek(&self) -> bool {
        self.t().seekable
    }
    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }
}

/// gives the work to the one that runs already; false when there is none
pub fn pass(what: &[String]) -> bool {
    futures::executor::block_on(async {
        let c = zbus::Connection::session().await.ok()?;
        if !zbus::fdo::DBusProxy::new(&c)
            .await
            .ok()?
            .name_has_owner(NAME.try_into().unwrap())
            .await
            .unwrap_or(false)
        {
            return None;
        }
        c.call_method(
            Some(NAME),
            "/cloud/cyka/reef/Siren",
            Some(NAME),
            "Open",
            &(what,),
        )
        .await
        .ok()
    })
    .is_some()
}

/// speaks for the player from a thread of its own; every new state goes into the channel
pub fn begin(tx: Tx) -> async_channel::Sender<Told> {
    let (say, hear) = async_channel::unbounded::<Told>();
    std::thread::Builder::new()
        .name("bus".into())
        .spawn(move || {
            futures::executor::block_on(async move {
                let shared = Shared::default();
                let made = async {
                    let c = zbus::connection::Builder::session()
                        .serve_at("/cloud/cyka/reef/Siren", Main(tx.clone()))
                        .serve_at(AT, Root(tx.clone()))
                        .serve_at(AT, Player(tx, shared.clone()))
                        .build()
                        .await?;
                    use zbus::fdo::RequestNameFlags as F;
                    c.request_name_with_flags(MPRIS, F::DO_NOT_QUEUE).await?;
                    c.request_name_with_flags(NAME, F::DO_NOT_QUEUE).await?;
                    Ok::<_, zbus::Error>(c)
                }
                .await;
                let c = match made {
                    Ok(c) => c,
                    Err(e) => {
                        eprintln!("no bus: {e}");
                        return;
                    }
                };
                let Ok(p) = c.object_server().interface::<_, Player>(AT).await else {
                    return;
                };
                let mut cookie: Option<u32> = None;
                while let Ok(mut t) = hear.recv().await {
                    while let Ok(n) = hear.try_recv() {
                        t = n
                    }
                    let old = std::mem::replace(&mut *shared.lock().unwrap(), t.clone());
                    let (i, e) = (p.get().await, p.signal_emitter());
                    if (old.there, old.playing) != (t.there, t.playing) {
                        i.playback_status_changed(e).await.ok();
                    }
                    if (
                        &old.title,
                        &old.artist,
                        &old.album,
                        &old.art,
                        &old.url,
                        old.secs,
                    ) != (&t.title, &t.artist, &t.album, &t.art, &t.url, t.secs)
                        || old.there != t.there
                    {
                        i.metadata_changed(e).await.ok();
                    }
                    if old.there != t.there {
                        i.can_play_changed(e).await.ok();
                        i.can_pause_changed(e).await.ok();
                    }
                    if old.volume != t.volume {
                        i.volume_changed(e).await.ok();
                    }
                    if old.rate != t.rate {
                        i.rate_changed(e).await.ok();
                    }
                    if old.repeat != t.repeat {
                        i.loop_status_changed(e).await.ok();
                    }
                    if old.shuffle != t.shuffle {
                        i.shuffle_changed(e).await.ok();
                    }
                    if old.next != t.next {
                        i.can_go_next_changed(e).await.ok();
                    }
                    if old.prev != t.prev {
                        i.can_go_previous_changed(e).await.ok();
                    }
                    if old.seekable != t.seekable {
                        i.can_seek_changed(e).await.ok();
                    }
                    if old.jumps != t.jumps {
                        Player::seeked(e, NOW.load(Relaxed)).await.ok();
                    }
                    const S: &str = "org.freedesktop.ScreenSaver";
                    if t.awake && cookie.is_none() {
                        cookie = c
                            .call_method(
                                Some(S),
                                "/org/freedesktop/ScreenSaver",
                                Some(S),
                                "Inhibit",
                                &("player", "a video plays"),
                            )
                            .await
                            .ok()
                            .and_then(|r| r.body().deserialize::<u32>().ok());
                    } else if !t.awake
                        && let Some(k) = cookie.take()
                    {
                        c.call_method(
                            Some(S),
                            "/org/freedesktop/ScreenSaver",
                            Some(S),
                            "UnInhibit",
                            &(k,),
                        )
                        .await
                        .ok();
                    }
                }
            })
        })
        .ok();
    say
}
