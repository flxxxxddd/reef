//! what is on the screens, dot by dot: copied by wlr-screencopy, so that no other program is needed
use std::fs::File;
use std::os::fd::{AsFd, AsRawFd, FromRawFd};
use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};

use wayland_client::protocol::wl_output::{self, Transform, WlOutput};
use wayland_client::protocol::wl_shm::{Format, WlShm};
use wayland_client::protocol::{wl_buffer, wl_registry, wl_shm_pool};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_frame_v1::{
    self as frame, ZwlrScreencopyFrameV1 as Frame,
};
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1 as Copier;

/// one screen, the way it is looked at
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shot {
    /// of the output, for example DP-1
    pub name: String,
    pub wide: usize,
    pub high: usize,
    /// blue, green, red and 255, row by row: what gpui draws
    pub dots: Vec<u8>,
}

impl Shot {
    pub fn at(&self, x: usize, y: usize) -> Option<[u8; 3]> {
        if x >= self.wide || y >= self.high {
            return None;
        }
        let i = (y * self.wide + x) * 4;
        Some([self.dots[i + 2], self.dots[i + 1], self.dots[i]])
    }
}

/// how the compositor wants the memory to be
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    format: Format,
    wide: u32,
    high: u32,
    stride: u32,
}

struct Screen {
    out: WlOutput,
    name: String,
    turn: Transform,
    shape: Option<Shape>,
    memory: Option<File>,
    upside_down: bool,
    done: Option<bool>,
}

#[derive(Default)]
struct State {
    shm: Option<WlShm>,
    copier: Option<Copier>,
    screens: Vec<Screen>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        s: &mut Self,
        r: &wl_registry::WlRegistry,
        e: wl_registry::Event,
        _: &(),
        _: &Connection,
        q: &QueueHandle<Self>,
    ) {
        let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = e
        else {
            return;
        };
        match interface.as_str() {
            "wl_shm" => s.shm = Some(r.bind(name, 1, q, ())),
            "zwlr_screencopy_manager_v1" => s.copier = Some(r.bind(name, version.min(3), q, ())),
            // since 4 an output knows its name
            "wl_output" if version >= 4 => {
                let out = r.bind(name, 4, q, s.screens.len());
                s.screens.push(Screen {
                    out,
                    name: String::new(),
                    turn: Transform::Normal,
                    shape: None,
                    memory: None,
                    upside_down: false,
                    done: None,
                })
            }
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, usize> for State {
    fn event(
        s: &mut Self,
        _: &WlOutput,
        e: wl_output::Event,
        n: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            wl_output::Event::Geometry {
                transform: WEnum::Value(t),
                ..
            } => s.screens[*n].turn = t,
            wl_output::Event::Name { name } => s.screens[*n].name = name,
            _ => {}
        }
    }
}

impl Dispatch<Frame, usize> for State {
    fn event(
        s: &mut Self,
        f: &Frame,
        e: frame::Event,
        n: &usize,
        _: &Connection,
        q: &QueueHandle<Self>,
    ) {
        match e {
            frame::Event::Buffer {
                format: WEnum::Value(format),
                width,
                height,
                stride,
            } if order(format).is_some() => {
                let x = &mut s.screens[*n];
                x.shape.get_or_insert(Shape {
                    format,
                    wide: width,
                    high: height,
                    stride,
                });
                // before 3 nothing says that this was the last offer
                if f.version() < 3 {
                    s.copy(f, *n, q)
                }
            }
            frame::Event::BufferDone => s.copy(f, *n, q),
            frame::Event::Flags {
                flags: WEnum::Value(v),
            } => s.screens[*n].upside_down = v.contains(frame::Flags::YInvert),
            frame::Event::Ready { .. } => s.screens[*n].done = Some(true),
            frame::Event::Failed => s.screens[*n].done = Some(false),
            _ => {}
        }
    }
}

delegate_noop!(State: ignore WlShm);
delegate_noop!(State: ignore Copier);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_buffer::WlBuffer);

impl State {
    fn copy(&mut self, f: &Frame, n: usize, q: &QueueHandle<Self>) {
        let x = &mut self.screens[n];
        if x.memory.is_some() {
            return;
        }
        let made = x.shape.zip(self.shm.as_ref()).and_then(|(s, shm)| {
            let bytes = i32::try_from(s.stride as u64 * s.high as u64).ok()?;
            let m = memory(bytes as u64).ok()?;
            let pool = shm.create_pool(m.as_fd(), bytes, q, ());
            let b = pool.create_buffer(
                0,
                s.wide as i32,
                s.high as i32,
                s.stride as i32,
                s.format,
                q,
                (),
            );
            f.copy(&b);
            pool.destroy();
            Some(m)
        });
        if made.is_none() {
            x.done = Some(false)
        }
        x.memory = made;
    }
}

/// memory without a name that the compositor can write to
fn memory(bytes: u64) -> std::io::Result<File> {
    // SAFETY: the name ends with a zero, and nobody else has the descriptor yet
    let f = unsafe {
        let fd = libc::memfd_create(c"reef-cuttle".as_ptr(), libc::MFD_CLOEXEC);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        File::from_raw_fd(fd)
    };
    f.set_len(bytes)?;
    Ok(f)
}

/// where red, green and blue are: bytes of a dot, bits of a part, and how far each is shifted
fn order(f: Format) -> Option<(usize, u32, [u32; 3])> {
    Some(match f {
        Format::Argb8888 | Format::Xrgb8888 => (4, 8, [16, 8, 0]),
        Format::Abgr8888 | Format::Xbgr8888 => (4, 8, [0, 8, 16]),
        Format::Rgba8888 | Format::Rgbx8888 => (4, 8, [24, 16, 8]),
        Format::Bgra8888 | Format::Bgrx8888 => (4, 8, [8, 16, 24]),
        Format::Argb2101010 | Format::Xrgb2101010 => (4, 10, [20, 10, 0]),
        Format::Abgr2101010 | Format::Xbgr2101010 => (4, 10, [0, 10, 20]),
        Format::Rgb888 => (3, 8, [16, 8, 0]),
        Format::Bgr888 => (3, 8, [0, 8, 16]),
        _ => return None,
    })
}

/// from the memory of the compositor, which has the screen as it hangs on the wall, to how it is looked at
fn upright(raw: &[u8], s: Shape, turn: Transform, upside_down: bool, name: String) -> Option<Shot> {
    let (bytes, bits, at) = order(s.format)?;
    let (bw, bh, stride) = (s.wide as usize, s.high as usize, s.stride as usize);
    if stride < bw * bytes || raw.len() < stride * bh {
        return None;
    }
    let (wide, high) = if matches!(
        turn,
        Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270
    ) {
        (bh, bw)
    } else {
        (bw, bh)
    };
    let most = (1u32 << bits) - 1;
    let mut dots = Vec::with_capacity(wide * high * 4);
    for y in 0..high {
        for x in 0..wide {
            let (bx, by) = match turn {
                Transform::_90 => (y, wide - 1 - x),
                Transform::_180 => (wide - 1 - x, high - 1 - y),
                Transform::_270 => (high - 1 - y, x),
                Transform::Flipped => (wide - 1 - x, y),
                Transform::Flipped90 => (y, x),
                Transform::Flipped180 => (x, high - 1 - y),
                Transform::Flipped270 => (high - 1 - y, wide - 1 - x),
                _ => (x, y),
            };
            let by = if upside_down { bh - 1 - by } else { by };
            let i = by * stride + bx * bytes;
            let v = raw[i..i + bytes]
                .iter()
                .rev()
                .fold(0u32, |v, b| v << 8 | *b as u32);
            let [r, g, b] = at.map(|k| (((v >> k & most) * 255 + most / 2) / most) as u8);
            dots.extend([b, g, r, 255])
        }
    }
    Some(Shot {
        name,
        wide,
        high,
        dots,
    })
}

/// waits for the compositor, but not forever: a screen that sleeps never answers
fn until(
    c: &Connection,
    q: &mut EventQueue<State>,
    s: &mut State,
    end: Instant,
    ok: impl Fn(&State) -> bool,
) -> Result<(), String> {
    let say = |e: &dyn std::fmt::Display| format!("the compositor: {e}");
    while !ok(s) {
        if q.dispatch_pending(s).map_err(|e| say(&e))? > 0 {
            continue;
        }
        c.flush().map_err(|e| say(&e))?;
        let Some(g) = q.prepare_read() else { continue };
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        let mut p = libc::pollfd {
            fd: g.connection_fd().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one descriptor, and it lives as long as the guard
        if unsafe { libc::poll(&mut p, 1, left.as_millis() as i32 + 1) } > 0 {
            g.read().map_err(|e| say(&e))?;
        }
    }
    Ok(())
}

/// all screens as they are now. An error when this desktop does not let programs copy them
pub fn shots() -> Result<Vec<Shot>, String> {
    let c = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let (mut q, mut s) = (c.new_event_queue(), State::default());
    let h = q.handle();
    c.display().get_registry(&h, ());
    // once for what there is, once more for what the outputs say about themselves
    for _ in 0..2 {
        q.roundtrip(&mut s).map_err(|e| e.to_string())?;
    }
    let copier = s
        .copier
        .clone()
        .ok_or("this desktop does not let programs copy the screen")?;
    let frames: Vec<Frame> = s
        .screens
        .iter()
        .enumerate()
        .map(|(n, x)| copier.capture_output(0, &x.out, &h, n))
        .collect();
    let end = Instant::now() + Duration::from_millis(1500);
    until(&c, &mut q, &mut s, end, |s| {
        s.screens.iter().all(|x| x.done.is_some())
    })?;
    for f in frames {
        f.destroy()
    }
    // every screen on a thread of its own: millions of dots are turned around
    let v: Vec<Shot> = std::thread::scope(|t| {
        let v: Vec<_> = s
            .screens
            .into_iter()
            .filter(|x| x.done == Some(true))
            .map(|x| {
                t.spawn(move || {
                    let (s, m) = (x.shape?, x.memory?);
                    let mut raw = vec![0; s.stride as usize * s.high as usize];
                    m.read_exact_at(&mut raw, 0).ok()?;
                    upright(&raw, s, x.turn, x.upside_down, x.name)
                })
            })
            .collect();
        v.into_iter()
            .filter_map(|h| h.join().ok().flatten())
            .collect()
    });
    if v.is_empty() {
        return Err("the screen could not be copied".into());
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// two rows of three dots, with an empty place at the end of each row
    fn raw(f: Format, rows: [[[u32; 3]; 3]; 2]) -> (Vec<u8>, Shape) {
        let (bytes, _, at) = order(f).unwrap();
        let mut v = vec![];
        for r in rows {
            for d in r {
                let x = (0..3).fold(0u32, |x, i| x | d[i] << at[i]);
                v.extend(&x.to_le_bytes()[..bytes])
            }
            v.extend([7; 5])
        }
        let shape = Shape {
            format: f,
            wide: 3,
            high: 2,
            stride: (3 * bytes + 5) as u32,
        };
        (v, shape)
    }
    const A: [[[u32; 3]; 3]; 2] = [
        [[1, 2, 3], [4, 5, 6], [7, 8, 9]],
        [[10, 11, 12], [13, 14, 15], [16, 17, 255]],
    ];
    fn reds(s: &Shot) -> Vec<Vec<u8>> {
        (0..s.high)
            .map(|y| (0..s.wide).map(|x| s.at(x, y).unwrap()[0]).collect())
            .collect()
    }

    #[test]
    fn every_order_of_bytes() {
        for f in [
            Format::Xrgb8888,
            Format::Abgr8888,
            Format::Rgbx8888,
            Format::Bgra8888,
            Format::Rgb888,
            Format::Bgr888,
        ] {
            let (r, s) = raw(f, A);
            let x = upright(&r, s, Transform::Normal, false, "a".into()).unwrap();
            assert_eq!((x.wide, x.high), (3, 2));
            assert_eq!(x.at(2, 1), Some([16, 17, 255]), "{f:?}");
            assert_eq!(x.at(1, 0), Some([4, 5, 6]), "{f:?}");
            assert_eq!((x.at(3, 0), x.at(0, 2)), (None, None));
            assert_eq!(x.dots[..4], [3, 2, 1, 255])
        }
        // ten bits: the ends and the middle of the scale stay where they are
        let deep = A.map(|r| r.map(|_| [1023, 514, 0]));
        for f in [Format::Xrgb2101010, Format::Xbgr2101010] {
            let (r, s) = raw(f, deep);
            let x = upright(&r, s, Transform::Normal, false, "a".into()).unwrap();
            assert_eq!(x.at(0, 0), Some([255, 128, 0]))
        }
        let (r, s) = raw(Format::Xrgb8888, A);
        assert_eq!(
            upright(&r[1..], s, Transform::Normal, false, "a".into()),
            None
        );
    }

    #[test]
    fn a_screen_that_was_turned() {
        let (r, s) = raw(Format::Xrgb8888, A);
        let x = |t, u| reds(&upright(&r, s, t, u, "a".into()).unwrap());
        assert_eq!(x(Transform::Normal, false), [[1, 4, 7], [10, 13, 16]]);
        assert_eq!(x(Transform::Normal, true), [[10, 13, 16], [1, 4, 7]]);
        assert_eq!(x(Transform::_180, false), [[16, 13, 10], [7, 4, 1]]);
        assert_eq!(x(Transform::_90, false), [[10, 1], [13, 4], [16, 7]]);
        assert_eq!(x(Transform::_270, false), [[7, 16], [4, 13], [1, 10]]);
        assert_eq!(x(Transform::Flipped, false), [[7, 4, 1], [16, 13, 10]]);
        assert_eq!(x(Transform::Flipped180, false), [[10, 13, 16], [1, 4, 7]]);
        assert_eq!(x(Transform::Flipped90, false), [[1, 10], [4, 13], [7, 16]]);
        assert_eq!(x(Transform::Flipped270, false), [[16, 7], [13, 4], [10, 1]]);
    }
}
