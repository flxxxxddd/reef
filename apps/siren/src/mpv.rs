//! the engine: libmpv plays, and draws the picture into our memory as large as it is seen
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use gpui::RenderImage;
use image::{Frame, RgbaImage};

#[repr(C)]
struct RawEvent {
    id: c_int,
    error: c_int,
    reply: u64,
    data: *mut c_void,
}
#[repr(C)]
struct RawProp {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}
#[repr(C)]
struct RawEnd {
    reason: c_int,
    error: c_int,
}
#[repr(C)]
struct Param {
    kind: c_int,
    data: *mut c_void,
}

unsafe extern "C" {
    fn mpv_create() -> *mut c_void;
    fn mpv_initialize(m: *mut c_void) -> c_int;
    fn mpv_terminate_destroy(m: *mut c_void);
    fn mpv_set_option_string(m: *mut c_void, k: *const c_char, v: *const c_char) -> c_int;
    fn mpv_set_property_string(m: *mut c_void, k: *const c_char, v: *const c_char) -> c_int;
    fn mpv_command_async(m: *mut c_void, reply: u64, a: *const *const c_char) -> c_int;
    fn mpv_command(m: *mut c_void, a: *const *const c_char) -> c_int;
    fn mpv_observe_property(m: *mut c_void, reply: u64, k: *const c_char, format: c_int) -> c_int;
    fn mpv_wait_event(m: *mut c_void, secs: f64) -> *mut RawEvent;
    fn mpv_error_string(e: c_int) -> *const c_char;
    fn mpv_render_context_create(r: *mut *mut c_void, m: *mut c_void, p: *mut Param) -> c_int;
    fn mpv_render_context_set_update_callback(
        r: *mut c_void,
        f: Option<unsafe extern "C" fn(*mut c_void)>,
        d: *mut c_void,
    );
    fn mpv_render_context_update(r: *mut c_void) -> u64;
    fn mpv_render_context_render(r: *mut c_void, p: *mut Param) -> c_int;
    fn mpv_render_context_free(r: *mut c_void);
}

#[derive(Clone, Copy)]
struct Handle(*mut c_void);
// SAFETY: a client of mpv may be used from any thread, its header says so
unsafe impl Send for Handle {}

pub enum Event {
    /// a value changed; lists come as json, none when there is no such thing now
    Is(&'static str, Option<String>),
    Loaded,
    Failed(String),
    /// after a jump it plays again
    Jumped,
}

const WATCH: [&str; 18] = [
    "time-pos",
    "duration",
    "pause",
    "mute",
    "volume",
    "speed",
    "eof-reached",
    "paused-for-cache",
    "seekable",
    "dwidth",
    "dheight",
    "path",
    "media-title",
    "metadata",
    "track-list",
    "chapter-list",
    "playlist",
    "playlist-pos",
];

#[derive(Default)]
struct Wish {
    size: (u32, u32),
    told: bool,
    anew: bool,
    stop: bool,
}
type Desk = (Mutex<Wish>, Condvar);

pub struct Mpv {
    m: Handle,
    desk: Arc<Desk>,
    threads: Vec<JoinHandle<()>>,
    pub frames: async_channel::Receiver<Arc<RenderImage>>,
    pub events: async_channel::Receiver<Event>,
}

fn c(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap()
}

unsafe extern "C" fn told(d: *mut c_void) {
    // SAFETY: the desk lives until the context is freed, which happens in the thread that holds it
    let d = unsafe { &*(d as *const Desk) };
    d.0.lock().unwrap().told = true;
    d.1.notify_one();
}

impl Mpv {
    pub fn new(options: &[(&str, &str)]) -> Result<Mpv, String> {
        // SAFETY: plain calls with valid strings; mpv wants points in numbers, whatever the language is
        let m = unsafe {
            libc::setlocale(libc::LC_NUMERIC, c"C".as_ptr());
            Handle(mpv_create())
        };
        if m.0.is_null() {
            return Err("mpv did not start".into());
        }
        for (k, v) in options {
            // SAFETY: as above
            let e = unsafe { mpv_set_option_string(m.0, c(k).as_ptr(), c(v).as_ptr()) };
            if e < 0 {
                eprintln!("mpv does not take {k}={v}: {}", why(e))
            }
        }
        // SAFETY: as above
        let e = unsafe { mpv_initialize(m.0) };
        if e < 0 {
            return Err(why(e));
        }
        let (etx, events) = async_channel::unbounded();
        let (ftx, frames) = async_channel::bounded(1);
        let desk: Arc<Desk> = Arc::default();
        for (i, n) in WATCH.iter().enumerate() {
            unsafe { mpv_observe_property(m.0, i as u64, c(n).as_ptr(), 1) };
        }
        let mut r = null_mut();
        let mut p = [
            Param {
                kind: 1,
                data: c"sw".as_ptr() as *mut c_void,
            },
            Param {
                kind: 0,
                data: null_mut(),
            },
        ];
        // SAFETY: the list ends with a zero
        let e = unsafe { mpv_render_context_create(&mut r, m.0, p.as_mut_ptr()) };
        if e < 0 {
            unsafe { mpv_terminate_destroy(m.0) };
            return Err(why(e));
        }
        let (r, d) = (Handle(r), desk.clone());
        let a = std::thread::Builder::new()
            .name("frames".into())
            .spawn(move || draw(r, d, ftx))
            .map_err(|e| e.to_string())?;
        let b = std::thread::Builder::new()
            .name("events".into())
            .spawn(move || listen(m, etx))
            .map_err(|e| e.to_string())?;
        Ok(Mpv {
            m,
            desk,
            threads: vec![a, b],
            frames,
            events,
        })
    }

    fn call(&self, a: &[&str], wait: bool) {
        let v: Vec<CString> = a.iter().map(|s| c(s)).collect();
        let mut p: Vec<*const c_char> = v.iter().map(|s| s.as_ptr()).collect();
        p.push(null());
        // SAFETY: strings that live over the call, a zero at the end
        unsafe {
            if wait {
                mpv_command(self.m.0, p.as_ptr())
            } else {
                mpv_command_async(self.m.0, 0, p.as_ptr())
            }
        };
    }
    pub fn run(&self, a: &[&str]) {
        self.call(a, false)
    }
    /// not before it is done
    pub fn run_now(&self, a: &[&str]) {
        self.call(a, true)
    }
    pub fn set(&self, k: &str, v: &str) {
        unsafe { mpv_set_property_string(self.m.0, c(k).as_ptr(), c(v).as_ptr()) };
    }

    /// how large the picture is wanted, in dots of the screen
    pub fn size(&self, w: u32, h: u32) {
        let mut d = self.desk.0.lock().unwrap();
        if d.size != (w, h) {
            d.size = (w, h);
            d.anew = true;
            self.desk.1.notify_one()
        }
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        // who waits to hand a frame over gives up
        self.frames.close();
        self.desk.0.lock().unwrap().stop = true;
        self.desk.1.notify_one();
        let events = self.threads.pop();
        for t in self.threads.drain(..) {
            t.join().ok();
        }
        self.run(&["quit"]);
        if let Some(t) = events {
            t.join().ok();
        }
        // SAFETY: both threads are gone, nobody else has the handle
        unsafe { mpv_terminate_destroy(self.m.0) }
    }
}

fn why(e: c_int) -> String {
    unsafe { CStr::from_ptr(mpv_error_string(e)) }
        .to_string_lossy()
        .into_owned()
}

fn listen(m: Handle, tx: async_channel::Sender<Event>) {
    loop {
        // SAFETY: only this thread waits; what the event points to is valid until the next call
        let e = unsafe { &*mpv_wait_event(m.0, -1.) };
        let x = match e.id {
            1 => return,
            7 => {
                let d = unsafe { &*(e.data as *const RawEnd) };
                if d.reason != 4 {
                    continue;
                }
                Event::Failed(why(d.error))
            }
            8 => Event::Loaded,
            21 => Event::Jumped,
            22 => {
                let p = unsafe { &*(e.data as *const RawProp) };
                let v = (p.format == 1 && !p.data.is_null()).then(|| {
                    unsafe { CStr::from_ptr(*(p.data as *const *const c_char)) }
                        .to_string_lossy()
                        .into_owned()
                });
                let Some(n) = WATCH.get(e.reply as usize) else {
                    continue;
                };
                Event::Is(n, v)
            }
            _ => continue,
        };
        // nobody listens any more: go on until mpv says that it is over
        tx.try_send(x).ok();
    }
}

fn draw(r: Handle, d: Arc<Desk>, tx: async_channel::Sender<Arc<RenderImage>>) {
    // SAFETY: the desk is held here until the context is freed below
    unsafe {
        mpv_render_context_set_update_callback(r.0, Some(told), Arc::as_ptr(&d) as *mut c_void)
    };
    loop {
        let ((w, h), anew) = {
            let mut l = d.0.lock().unwrap();
            while !l.told && !l.anew && !l.stop {
                l = d.1.wait(l).unwrap()
            }
            if l.stop {
                break;
            }
            let anew = std::mem::take(&mut l.anew);
            l.told = false;
            (l.size, anew)
        };
        // SAFETY: the context is alive, and this is not its callback
        let new = unsafe { mpv_render_context_update(r.0) } & 1 != 0;
        if !new && !anew {
            continue;
        }
        let (seen, mut skip, mut wait) = (w > 1 && h > 1, 1 as c_int, new as c_int);
        let (mut size, mut stride) = (
            [w.max(2) as c_int, h.max(2) as c_int],
            w.max(2) as usize * 4,
        );
        let mut b = vec![0u8; if seen { stride * h as usize } else { 0 }];
        let mut p = vec![
            Param {
                kind: 17,
                data: size.as_mut_ptr().cast(),
            },
            Param {
                kind: 18,
                data: c"bgr0".as_ptr() as *mut c_void,
            },
            Param {
                kind: 19,
                data: (&raw mut stride).cast(),
            },
            Param {
                kind: 20,
                data: b.as_mut_ptr().cast(),
            },
            Param {
                kind: 12,
                data: (&raw mut wait).cast(),
            },
        ];
        // a frame that nobody sees still has to be taken
        if !seen {
            p = vec![Param {
                kind: 13,
                data: (&raw mut skip).cast(),
            }]
        }
        p.push(Param {
            kind: 0,
            data: null_mut(),
        });
        // SAFETY: the buffer is as large as the size and the stride say
        if unsafe { mpv_render_context_render(r.0, p.as_mut_ptr()) } < 0 || !seen {
            continue;
        }
        for x in b.as_chunks_mut::<4>().0 {
            x[3] = 255
        }
        let Some(i) = RgbaImage::from_raw(w, h, b) else {
            continue;
        };
        if tx
            .send_blocking(Arc::new(RenderImage::new(vec![Frame::new(i)])))
            .is_err()
        {
            break;
        }
    }
    // SAFETY: freed once, by the thread that used it; no callback comes after it
    unsafe { mpv_render_context_free(r.0) };
    drop(d);
}
