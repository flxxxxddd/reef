//! what moves: a value goes to its new place instead of jumping there, in the manner of the shell.
//! And the few choices of the user that everything drawn has to know
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::Instant;

struct Glide {
    from: f32,
    to: f32,
    at: Instant,
    ms: f32,
    over: f32,
    seen: u64,
}

impl Glide {
    /// where it is, and whether it still goes
    fn now(&self) -> (f32, bool) {
        if self.ms <= 0. {
            return (self.to, false);
        }
        let p = self.at.elapsed().as_secs_f32() * 1000. / self.ms;
        if p >= 1. {
            (self.to, false)
        } else {
            (self.from + (self.to - self.from) * back(p, self.over), true)
        }
    }
}

#[derive(Default)]
struct State {
    /// the window that is drawn now, and how many times it was
    scope: u64,
    frame: u64,
    frames: HashMap<u64, u64>,
    glides: HashMap<(u64, u64), Glide>,
    hot: HashMap<(u64, u64), u64>,
    down: HashMap<(u64, u64), u64>,
    live: bool,
    speed: f32,
}

/// what the user chose; the movement is none, calm or lively
#[derive(Clone, Debug)]
pub struct Style {
    pub density: f32,
    pub corners: f32,
    pub motion: u8,
    pub folder: Option<f32>,
    pub tints: BTreeMap<PathBuf, f32>,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            density: 1.,
            corners: 15.,
            motion: 2,
            folder: None,
            tints: BTreeMap::new(),
        }
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
    static STYLE: RefCell<Style> = const { RefCell::new(Style { density: 1., corners: 15., motion: 2, folder: None, tints: BTreeMap::new() }) };
}

/// from 0 to 1, a little over it and back when `over` is not 0
pub fn back(p: f32, over: f32) -> f32 {
    let q = p.clamp(0., 1.) - 1.;
    1. + (over + 1.) * q * q * q + over * q * q
}

pub fn key(x: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    x.hash(&mut h);
    h.finish()
}

pub fn wear(s: Style) {
    STYLE.with_borrow_mut(|x| {
        *x = Style {
            density: s.density.clamp(0.6, 1.8),
            corners: s.corners.clamp(0., 30.),
            ..s
        }
    })
}
pub fn density() -> f32 {
    STYLE.with_borrow(|s| s.density)
}
pub fn corners() -> f32 {
    STYLE.with_borrow(|s| s.corners)
}
/// none, calm, lively
pub fn factor() -> f32 {
    STYLE.with_borrow(|s| if s.motion == 0 { 0. } else { 1. })
}
fn lively() -> bool {
    STYLE.with_borrow(|s| s.motion > 1)
}
/// the colour a folder was given, or the one of all folders
pub fn tint(p: &Path) -> Option<f32> {
    STYLE.with_borrow(|s| s.tints.get(p).copied().or(s.folder))
}

/// a window begins to draw itself; what was not drawn the last time is forgotten
pub fn begin(scope: u64, speed: f32) {
    STATE.with_borrow_mut(|s| {
        let f = s.frames.entry(scope).or_default();
        *f += 1;
        (s.scope, s.frame, s.live, s.speed) = (scope, *f, false, speed);
        let f = s.frame;
        s.glides.retain(|k, g| k.0 != scope || g.seen + 1 >= f);
        s.hot.retain(|k, n| k.0 != scope || *n + 1 >= f);
        s.down.retain(|k, n| k.0 != scope || *n + 1 >= f);
    });
}

/// something still moves: another frame is needed
pub fn live() -> bool {
    STATE.with_borrow(|s| s.live)
}
pub fn alive() {
    STATE.with_borrow_mut(|s| s.live = true)
}

/// seen for the first time it begins at `first`
pub fn glide_from(k: u64, first: f32, to: f32, ms: f32, over: f32) -> f32 {
    let over = if lively() { over } else { 0. };
    STATE.with_borrow_mut(|s| {
        if s.speed <= 0.01 {
            return to;
        }
        let (ms, seen) = (ms * s.speed, s.frame);
        let g = s.glides.entry((s.scope, k)).or_insert_with(|| Glide {
            from: first,
            to: first,
            at: Instant::now(),
            ms: 0.,
            over,
            seen,
        });
        g.seen = seen;
        if g.to != to {
            let v = g.now().0;
            *g = Glide {
                from: v,
                to,
                at: Instant::now(),
                ms,
                over,
                seen,
            }
        }
        let (v, more) = g.now();
        s.live |= more;
        v
    })
}

pub fn glide(k: u64, to: f32, ms: f32, over: f32) -> f32 {
    glide_from(k, to, to, ms, over)
}
pub fn turn(k: u64, on: bool, ms: f32, over: f32) -> f32 {
    glide(k, on as u8 as f32, ms, over)
}

pub fn hot(k: u64, on: bool) {
    STATE.with_borrow_mut(|s| {
        let (at, f) = ((s.scope, k), s.frame);
        if on {
            s.hot.insert(at, f);
        } else {
            s.hot.remove(&at);
            s.down.remove(&at);
        }
    })
}
pub fn press(k: u64, on: bool) {
    STATE.with_borrow_mut(|s| {
        let (at, f) = ((s.scope, k), s.frame);
        if on {
            s.down.insert(at, f);
        } else {
            s.down.remove(&at);
        }
    })
}

fn held(k: u64, down: bool) -> bool {
    STATE.with_borrow_mut(|s| {
        let (at, f) = ((s.scope, k), s.frame);
        let m = if down { &mut s.down } else { &mut s.hot };
        m.get_mut(&at).map(|n| *n = f).is_some()
    })
}

/// how much the pointer is over it
pub fn warm(k: u64) -> f32 {
    let on = held(k, false);
    turn(key((k, "warm")), on, if on { 130. } else { 240. }, 0.)
}

/// how large it is: more under the pointer, less under the finger, and a spring after it
pub fn squeeze(k: u64) -> f32 {
    let (down, over) = (held(k, true), held(k, false));
    glide(
        key((k, "squeeze")),
        if down {
            0.82
        } else if over {
            1.1
        } else {
            1.
        },
        if down { 90. } else { 320. },
        if down { 0. } else { 3. },
    )
}

/// the things of a new place come one after another
pub fn landing(at: Instant, n: usize) -> f32 {
    let speed = STATE.with_borrow(|s| s.speed);
    if speed <= 0.01 {
        return 1.;
    }
    let p = (at.elapsed().as_secs_f32() * 1000. / speed - n.min(26) as f32 * 11.) / 330.;
    if p >= 1. {
        return 1.;
    }
    alive();
    back(p.max(0.), if lively() { 1.3 } else { 0. })
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    #[test]
    fn it_goes_and_arrives() {
        begin(1, 1.);
        assert_eq!(glide(7, 0., 40., 0.), 0.);
        assert!(!live());
        begin(1, 1.);
        assert!(glide(7, 1., 40., 0.) < 0.5 && live());
        std::thread::sleep(std::time::Duration::from_millis(50));
        begin(1, 1.);
        assert_eq!(glide(7, 1., 40., 0.), 1.);
        // away for a while: it stands where it should at once
        begin(1, 1.);
        begin(1, 1.);
        assert_eq!(glide(7, 5., 40., 0.), 5.);
        begin(1, 0.);
        assert_eq!(glide(7, 9., 40., 0.), 9.);
        assert_eq!((back(0., 1.3), back(1., 1.3)), (0., 1.));
    }
}
