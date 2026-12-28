//! all notes as points and the links between them as lines; it finds its form by itself
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use coral::kit::*;
use coral::theme::{Theme, mix};
use coral::win::*;
use gpui::prelude::*;
use gpui::*;

use crate::links::{Index, Out};
use crate::notes::Notes;

/// points push each other away only when they are nearer than this
const FAR: f32 = 190.;

#[derive(Default)]
pub struct Sim {
    pub at: Vec<(f32, f32)>,
    v: Vec<(f32, f32)>,
    pub ties: Vec<(usize, usize)>,
    ties_of: Vec<f32>,
    /// how much it still moves, 1 to 0
    pub heat: f32,
    held: Option<usize>,
}

impl Sim {
    pub fn new(at: Vec<(f32, f32)>, ties: Vec<(usize, usize)>) -> Sim {
        let mut n = vec![0.; at.len()];
        for (a, b) in &ties {
            n[*a] += 1.;
            n[*b] += 1.
        }
        Sim {
            v: vec![(0., 0.); at.len()],
            at,
            ties,
            ties_of: n,
            heat: 1.,
            held: None,
        }
    }
    pub fn step(&mut self) {
        let k = self.heat;
        let mut cells: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        let cell = |p: (f32, f32)| ((p.0 / FAR).floor() as i32, (p.1 / FAR).floor() as i32);
        for (i, p) in self.at.iter().enumerate() {
            cells.entry(cell(*p)).or_default().push(i)
        }
        for i in 0..self.at.len() {
            let (p, c) = (self.at[i], cell(self.at[i]));
            let (mut fx, mut fy) = (0., 0.);
            for x in -1..=1 {
                for y in -1..=1 {
                    let Some(v) = cells.get(&(c.0 + x, c.1 + y)) else {
                        continue;
                    };
                    // in a crowd some of them speak for all
                    let hop = v.len() / 60 + 1;
                    for j in v.iter().skip(i % hop).step_by(hop).filter(|j| **j != i) {
                        let (mut dx, mut dy) = (p.0 - self.at[*j].0, p.1 - self.at[*j].1);
                        if dx == 0. && dy == 0. {
                            // two on one place: each goes its own way
                            (dx, dy) = if i < *j { (0.5, 0.3) } else { (-0.5, -0.3) }
                        }
                        let d2 = (dx * dx + dy * dy).max(16.);
                        if d2 < FAR * FAR {
                            let f = (2600. / d2 - 2600. / (FAR * FAR)) * hop as f32;
                            let d = d2.sqrt();
                            fx += dx / d * f;
                            fy += dy / d * f
                        }
                    }
                }
            }
            // and all of them belong together
            fx -= p.0 * 0.022;
            fy -= p.1 * 0.022;
            self.v[i].0 += fx * k;
            self.v[i].1 += fy * k
        }
        for &(a, b) in &self.ties {
            let (dx, dy) = (self.at[b].0 - self.at[a].0, self.at[b].1 - self.at[a].1);
            let d = (dx * dx + dy * dy).sqrt().max(0.1);
            // the one with many ties moves less
            let (na, nb) = (self.ties_of[a], self.ties_of[b]);
            let f = (d - 78.) / d * 0.36 * k / na.min(nb).max(1.).sqrt();
            let s = na / (na + nb);
            self.v[a].0 += dx * f * (1. - s);
            self.v[a].1 += dy * f * (1. - s);
            self.v[b].0 -= dx * f * s;
            self.v[b].1 -= dy * f * s
        }
        for i in 0..self.at.len() {
            let v = &mut self.v[i];
            *v = (v.0 * 0.62, v.1 * 0.62);
            if self.held == Some(i) {
                *v = (0., 0.);
                continue;
            }
            let fast = (v.0 * v.0 + v.1 * v.1).sqrt().max(0.001);
            let cut = (34. / fast).min(1.);
            self.at[i].0 += v.0 * cut;
            self.at[i].1 += v.1 * cut
        }
        self.heat *= 0.982;
        if self.heat < 0.012 {
            self.heat = 0.
        }
    }
    /// as far as it comes in this time
    pub fn run(&mut self, time: Duration) {
        let t = Instant::now();
        while self.heat > 0. && t.elapsed() < time {
            self.step()
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Note(PathBuf),
    /// links lead to it, but nobody has written it
    Missing,
    Tag,
}

pub struct Node {
    pub name: SharedString,
    pub what: What,
    ties: usize,
}

pub struct Graph {
    pub sim: Sim,
    pub nodes: Vec<Node>,
    /// only what is near the open note
    pub near: bool,
    pub tags: bool,
    pan: (f32, f32),
    zoom: f32,
    /// it looks at all of them until somebody moves it
    whole: bool,
    over: Option<usize>,
    pull: Option<Pull>,
    room: Bounds<Pixels>,
}

#[derive(Clone, Copy)]
struct Pull {
    node: Option<usize>,
    from: Point<Pixels>,
    last: Point<Pixels>,
    moved: bool,
}

impl Default for Graph {
    fn default() -> Self {
        Graph {
            sim: Sim::default(),
            nodes: vec![],
            near: false,
            tags: false,
            pan: (0., 0.),
            zoom: 1.,
            whole: true,
            over: None,
            pull: None,
            room: Bounds::default(),
        }
    }
}

impl Graph {
    /// from the notes of now; what was there keeps its place
    pub fn fill(&mut self, x: &Index, now: Option<&Path>, calm: bool) {
        let key = |n: &Node| match &n.what {
            What::Note(p) => p.to_string_lossy().into_owned(),
            What::Missing => format!("?{}", n.name.to_lowercase()),
            What::Tag => format!("#{}", n.name.to_lowercase()),
        };
        let mut nodes: Vec<Node> = x
            .paths
            .iter()
            .zip(&x.names)
            .map(|(p, n)| Node {
                name: n.clone().into(),
                what: What::Note(p.clone()),
                ties: 0,
            })
            .collect();
        let (mut ties, mut other) = (vec![], HashMap::<String, usize>::new());
        let mut more = |nodes: &mut Vec<Node>, n: Node| {
            *other.entry(key(&n)).or_insert_with(|| {
                nodes.push(n);
                nodes.len() - 1
            })
        };
        let mut seen = HashSet::new();
        for (i, out) in x.out.iter().enumerate() {
            for o in out {
                let k = match o {
                    Out::To(k) => *k,
                    Out::Missing(n) => more(
                        &mut nodes,
                        Node {
                            name: n.clone().into(),
                            what: What::Missing,
                            ties: 0,
                        },
                    ),
                };
                if seen.insert((i.min(k), i.max(k))) {
                    ties.push((i, k))
                }
            }
            if self.tags {
                for t in x.tags.get(i).into_iter().flatten() {
                    let k = more(
                        &mut nodes,
                        Node {
                            name: format!("#{t}").into(),
                            what: What::Tag,
                            ties: 0,
                        },
                    );
                    ties.push((i, k))
                }
            }
        }
        if self.near
            && let Some(me) = now.and_then(|p| x.of(p))
        {
            // two steps from the open note
            let mut keep = HashSet::from([me]);
            for _ in 0..2 {
                let more: Vec<usize> = ties
                    .iter()
                    .filter_map(|(a, b)| {
                        if keep.contains(a) {
                            Some(*b)
                        } else {
                            keep.contains(b).then_some(*a)
                        }
                    })
                    .collect();
                keep.extend(more)
            }
            let mut to = HashMap::new();
            nodes = nodes
                .into_iter()
                .enumerate()
                .filter(|(i, _)| keep.contains(i))
                .enumerate()
                .map(|(k, (i, n))| {
                    to.insert(i, k);
                    n
                })
                .collect();
            ties = ties
                .iter()
                .filter_map(|(a, b)| Some((*to.get(a)?, *to.get(b)?)))
                .collect()
        }
        for (a, b) in &ties {
            nodes[*a].ties += 1;
            nodes[*b].ties += 1
        }
        let old: HashMap<String, (f32, f32)> = self
            .nodes
            .iter()
            .zip(&self.sim.at)
            .map(|(n, p)| (key(n), *p))
            .collect();
        let same = nodes.len() == self.nodes.len()
            && ties == self.sim.ties
            && nodes.iter().all(|n| old.contains_key(&key(n)));
        if same {
            // only names or the order may be new
            let at = nodes.iter().map(|n| old[&key(n)]).collect();
            let heat = self.sim.heat;
            self.sim = Sim::new(at, ties);
            self.sim.heat = heat;
        } else {
            let at = nodes
                .iter()
                .enumerate()
                .map(|(i, n)| {
                    old.get(&key(n)).copied().unwrap_or_else(|| {
                        // a spiral like that of a sunflower
                        let (r, a) = (26. * (i as f32 + 0.5).sqrt(), i as f32 * 2.399_963);
                        (r * a.cos(), r * a.sin())
                    })
                })
                .collect();
            let known = nodes.iter().filter(|n| old.contains_key(&key(n))).count();
            self.sim = Sim::new(at, ties);
            if known * 2 > nodes.len() {
                self.sim.heat = 0.35
            }
            // the first picture is no knot already
            self.sim
                .run(Duration::from_millis(if calm { 600 } else { 40 }));
            if calm {
                self.sim.heat = 0.
            }
        }
        self.nodes = nodes;
        self.over = None;
        self.pull = None;
    }
    pub fn moves(&self) -> bool {
        self.sim.heat > 0.
    }
    pub fn all(&mut self) {
        self.whole = true
    }

    fn fit(&mut self) {
        let (w, h) = (
            f32::from(self.room.size.width),
            f32::from(self.room.size.height),
        );
        if !self.whole || self.sim.at.is_empty() || w < 10. || h < 10. {
            return;
        }
        let (mut a, mut z) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
        for p in &self.sim.at {
            a = (a.0.min(p.0), a.1.min(p.1));
            z = (z.0.max(p.0), z.1.max(p.1))
        }
        let k = ((w - 130.) / (z.0 - a.0).max(1.)).min((h - 110.) / (z.1 - a.1).max(1.));
        self.zoom = k.clamp(0.05, 2.);
        self.pan = (-(a.0 + z.0) / 2. * self.zoom, -(a.1 + z.1) / 2. * self.zoom)
    }
    fn place(&self, p: (f32, f32)) -> Point<Pixels> {
        let c = self.room.center();
        point(
            c.x + px(p.0 * self.zoom + self.pan.0),
            c.y + px(p.1 * self.zoom + self.pan.1),
        )
    }
    fn back(&self, p: Point<Pixels>) -> (f32, f32) {
        let c = self.room.center();
        (
            (f32::from(p.x - c.x) - self.pan.0) / self.zoom,
            (f32::from(p.y - c.y) - self.pan.1) / self.zoom,
        )
    }
    fn size(&self, i: usize) -> f32 {
        (4. + (self.nodes[i].ties as f32).sqrt() * 1.9).min(17.) * self.zoom.sqrt().clamp(0.45, 1.5)
    }
    fn under(&self, p: Point<Pixels>) -> Option<usize> {
        let mut best = None;
        for i in 0..self.nodes.len() {
            let q = self.place(self.sim.at[i]);
            let d = f32::from(q.x - p.x).hypot(f32::from(q.y - p.y));
            if d < self.size(i) + 5. && best.is_none_or(|(_, b)| d < b) {
                best = Some((i, d))
            }
        }
        best.map(|b| b.0)
    }
    fn closer(&mut self, p: Point<Pixels>, by: f32) {
        self.whole = false;
        let was = self.back(p);
        self.zoom = (self.zoom * by).clamp(0.05, 5.);
        let c = self.room.center();
        self.pan = (
            f32::from(p.x - c.x) - was.0 * self.zoom,
            f32::from(p.y - c.y) - was.1 * self.zoom,
        )
    }
    pub fn step_in(&mut self, by: f32) {
        let c = self.room.center();
        self.closer(c, by)
    }
}

#[cfg(test)]
impl Graph {
    pub fn seen(&self, name: &str) -> Option<Point<Pixels>> {
        let i = self.nodes.iter().position(|n| n.name == name)?;
        Some(self.place(self.sim.at[i]))
    }
}

fn dot(c: Point<Pixels>, r: f32, bg: Hsla, ring: Option<Hsla>) -> PaintQuad {
    let b = Bounds::new(
        point(c.x - px(r), c.y - px(r)),
        size(px(r * 2.), px(r * 2.)),
    );
    let q = fill(b, bg).corner_radii(px(r));
    match ring {
        Some(c) => q.border_widths(px(1.5)).border_color(c),
        None => q,
    }
}

fn paint(s: &Entity<Notes>, b: Bounds<Pixels>, t: &Theme, w: &mut Window, cx: &mut App) {
    s.update(cx, |s, _| {
        let g = &mut s.graph;
        g.room = b;
        g.fit()
    });
    let s = s.read(cx);
    let (g, now) = (&s.graph, s.path_now());
    let at: Vec<Point<Pixels>> = g.sim.at.iter().map(|p| g.place(*p)).collect();
    let near: Option<HashSet<usize>> = g.over.map(|o| {
        g.sim
            .ties
            .iter()
            .filter(|(a, b)| *a == o || *b == o)
            .flat_map(|(a, b)| [*a, *b])
            .chain([o])
            .collect()
    });
    let seen = b.dilate(px(30.));
    // lines of one colour are one path; a very long one is too much for the painter
    let lines = |v: Vec<&(usize, usize)>, wide: f32, c: Hsla, w: &mut Window| {
        for v in v.chunks(400) {
            let mut p = PathBuilder::stroke(px(wide));
            for (a, z) in v {
                p.move_to(at[*a]);
                p.line_to(at[*z])
            }
            if let Ok(p) = p.build() {
                w.paint_path(p, c)
            }
        }
    };
    let there = |(a, z): &&(usize, usize)| {
        at[*a] != at[*z]
            && Bounds::from_corners(at[*a].min(&at[*z]), at[*a].max(&at[*z])).intersects(&seen)
    };
    let (lit, dim): (Vec<_>, Vec<_>) = g
        .sim
        .ties
        .iter()
        .filter(there)
        .partition(|(a, z)| g.over.is_some_and(|o| o == *a || o == *z));
    let quiet = if near.is_some() { 0.12 } else { 0.32 };
    lines(dim, 1., t.muted.alpha(quiet), w);
    lines(lit, 1.6, t.accent.alpha(0.8), w);
    for (i, p) in at.iter().enumerate().filter(|(_, p)| seen.contains(*p)) {
        let n = &g.nodes[i];
        let on = matches!(&n.what, What::Note(p) if Some(p) == now.as_ref());
        let c = match n.what {
            What::Note(_) if on || g.over == Some(i) => t.accent,
            What::Note(_) => mix(t.muted, t.fg, 0.45),
            What::Tag => mix(t.accent, t.muted, 0.35),
            What::Missing => t.panel,
        };
        let far = near.as_ref().is_some_and(|v| !v.contains(&i));
        let ring = (n.what == What::Missing).then_some(t.muted.alpha(if far { 0.25 } else { 0.8 }));
        if on {
            w.paint_quad(dot(*p, g.size(i) + 5., t.accent.alpha(0.22), None))
        }
        w.paint_quad(dot(
            *p,
            g.size(i),
            if far { mix(t.panel, c, 0.25) } else { c },
            ring,
        ))
    }
    // names: of what is looked at, then of those with the most ties while there is room
    let mut v: Vec<usize> = (0..at.len()).filter(|i| seen.contains(&at[*i])).collect();
    v.sort_by_key(|i| {
        (
            g.over != Some(*i),
            near.as_ref().is_some_and(|v| !v.contains(i)),
            std::cmp::Reverse(g.nodes[*i].ties),
        )
    });
    let font = w.text_style().font();
    let (mut taken, mut names): (Vec<Bounds<Pixels>>, _) = (vec![], vec![]);
    for i in v.into_iter().take(160) {
        let far = near.as_ref().is_some_and(|v| !v.contains(&i));
        if far || g.zoom < 0.35 && g.over.is_none() && g.nodes[i].ties < 6 {
            continue;
        }
        let name: String = g.nodes[i].name.chars().take(36).collect();
        let run = TextRun {
            len: name.len(),
            font: font.clone(),
            color: if g.over == Some(i) {
                t.fg
            } else {
                mix(t.muted, t.fg, 0.4)
            },
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let l = w.text_system().shape_line(
            name.replace(['\n', '\r'], " ").into(),
            px(11.5),
            &[run],
            None,
        );
        let o = point(at[i].x - l.width / 2., at[i].y + px(g.size(i) + 4.));
        let r = Bounds::new(o, size(l.width, px(15.)));
        if g.over != Some(i) && taken.iter().any(|x| x.intersects(&r)) {
            continue;
        }
        taken.push(r);
        names.push((l, o))
    }
    for (l, o) in names {
        l.paint(o, px(15.), TextAlign::Left, None, w, cx).ok();
    }
}

pub fn view(s: &mut Notes, t: &Theme, cx: &mut Context<Notes>) -> AnyElement {
    let me = cx.entity();
    let th = t.clone();
    let g = &s.graph;
    let count = (
        g.nodes
            .iter()
            .filter(|n| matches!(n.what, What::Note(_)))
            .count(),
        g.sim.ties.len(),
    );
    let busy = g.moves();
    let word = format!(
        "{}  ·  {}",
        coral::model::plural(count.0, "note"),
        coral::model::plural(count.1, "link")
    );
    div()
        .id("graph")
        .debug_selector(|| "graph".into())
        .size_full()
        .relative()
        .overflow_hidden()
        .cursor(if g.over.is_some() {
            CursorStyle::PointingHand
        } else {
            CursorStyle::OpenHand
        })
        .child(
            canvas(
                move |_, w, _| {
                    if busy {
                        w.request_animation_frame()
                    }
                },
                move |b, _, w, cx| {
                    w.with_content_mask(Some(ContentMask { bounds: b }), |w| {
                        paint(&me, b, &th, w, cx)
                    })
                },
            )
            .size_full(),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|s, e: &MouseDownEvent, _, cx| {
                let node = s.graph.under(e.position);
                s.graph.pull = Some(Pull {
                    node,
                    from: e.position,
                    last: e.position,
                    moved: false,
                });
                cx.stop_propagation()
            }),
        )
        .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
            let g = &mut s.graph;
            if e.pressed_button != Some(MouseButton::Left) {
                g.pull = None;
                g.sim.held = None
            }
            let Some(mut p) = g.pull else {
                let o = g.under(e.position);
                if o != g.over {
                    g.over = o;
                    cx.notify()
                }
                return;
            };
            let far = f32::from(e.position.x - p.from.x).hypot(f32::from(e.position.y - p.from.y));
            if !p.moved && far < 4. {
                return;
            }
            p.moved = true;
            g.whole = false;
            match p.node {
                Some(i) if i < g.sim.at.len() => {
                    g.sim.at[i] = g.back(e.position);
                    g.sim.held = Some(i);
                    g.sim.heat = g.sim.heat.max(0.3)
                }
                _ => {
                    g.pan.0 += f32::from(e.position.x - p.last.x);
                    g.pan.1 += f32::from(e.position.y - p.last.y)
                }
            }
            p.last = e.position;
            g.pull = Some(p);
            cx.notify()
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|s, _, w, cx| {
                s.graph.sim.held = None;
                let Some(p) = s.graph.pull.take() else {
                    return;
                };
                if p.moved {
                    return;
                }
                let Some(n) = p.node.and_then(|i| s.graph.nodes.get(i)) else {
                    return;
                };
                let (name, what) = (n.name.to_string(), n.what.clone());
                match what {
                    What::Note(p) => s.show_note(p, None, w, cx),
                    What::Missing => s.follow_name(&name, "", w, cx),
                    What::Tag => s.look_for(&name, w, cx),
                }
            }),
        )
        .on_scroll(cx.listener(|s, e: &ScrollEvent, _, cx| {
            let d = f32::from(e.delta.pixel_delta(px(40.)).y);
            s.graph
                .closer(e.position, (d * 0.0035).clamp(-0.6, 0.6).exp());
            cx.notify()
        }))
        .child(
            div()
                .absolute()
                .left(px(16.))
                .bottom(px(14.))
                .child(soft(word, t).text_size(px(11.5))),
        )
        .child(
            div()
                .absolute()
                .top(px(14.))
                .left(px(14.))
                .flex()
                .gap(px(6.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    chip("near", "near this note", g.near, t).on_click(cx.listener(
                        |s, _, _, cx| {
                            s.graph.near = !s.graph.near;
                            s.graph.all();
                            s.fill_graph(cx)
                        },
                    )),
                )
                .child(
                    chip("tags", "tags", g.tags, t).on_click(cx.listener(|s, _, _, cx| {
                        s.graph.tags = !s.graph.tags;
                        s.fill_graph(cx)
                    })),
                ),
        )
        .child(
            div()
                .absolute()
                .right(px(12.))
                .bottom(px(12.))
                .flex()
                .gap(px(4.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    round("out", "zoom-out", 32., false, t).on_click(cx.listener(|s, _, _, cx| {
                        s.graph.step_in(0.75);
                        cx.notify()
                    })),
                )
                .child(round("in", "zoom-in", 32., false, t).on_click(cx.listener(
                    |s, _, _, cx| {
                        s.graph.step_in(1.33);
                        cx.notify()
                    },
                )))
                .child(
                    round("fit", "maximize", 32., false, t).on_click(cx.listener(|s, _, _, cx| {
                        s.graph.all();
                        cx.notify()
                    })),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::Note;
    use core::prelude::v1::test;

    fn index(v: &[(&str, &str)]) -> Index {
        let notes: Vec<Note> = v
            .iter()
            .map(|(n, t)| Note {
                path: format!("/v/{n}.md").into(),
                name: n.to_string(),
                at: std::time::SystemTime::UNIX_EPOCH,
                text: t.to_string(),
            })
            .collect();
        Index::new(Path::new("/v"), &notes)
    }

    #[test]
    fn it_has_what_is_linked() {
        let x = index(&[
            ("a", "[[b]] [[b]] [[no]] #t"),
            ("b", "[[a]] [[c]]"),
            ("c", "[[d]]"),
            ("d", "[[e]]"),
            ("e", ""),
            ("lone", "#T"),
        ]);
        let mut g = Graph::default();
        g.fill(&x, None, true);
        assert_eq!((g.nodes.len(), g.sim.ties.len(), g.moves()), (7, 5, false));
        g.tags = true;
        g.fill(&x, None, true);
        assert_eq!((g.nodes.len(), g.sim.ties.len()), (8, 7));
        g.tags = false;
        g.near = true;
        g.fill(&x, Some(Path::new("/v/a.md")), true);
        let mut v: Vec<&str> = g.nodes.iter().map(|n| n.name.as_ref()).collect();
        v.sort();
        assert_eq!(v, ["a", "b", "c", "no"]);
    }

    #[test]
    fn it_finds_a_form() {
        // two families with one tie between them, all begin on one place
        let mut ties = vec![(0, 10)];
        for i in 1..10 {
            ties.push((0, i));
            ties.push((10, 10 + i))
        }
        let mut s = Sim::new(vec![(0., 0.); 20], ties);
        while s.heat > 0. {
            s.step()
        }
        let d = |a: usize, b: usize| (s.at[a].0 - s.at[b].0).hypot(s.at[a].1 - s.at[b].1);
        for (i, p) in s.at.iter().enumerate() {
            assert!(p.0.is_finite() && p.0.abs() < 1500.);
            for j in 0..i {
                assert!(d(i, j) > 14., "{i} {j} {}", d(i, j))
            }
        }
        let (own, other): (f32, f32) = (
            (1..10).map(|i| d(0, i)).sum(),
            (1..10).map(|i| d(0, 10 + i)).sum(),
        );
        assert!(own < other, "{own} {other}");
    }

    #[test]
    fn five_thousand_notes_are_quick() {
        let n = 5000;
        let at = (0..n)
            .map(|i| {
                let (r, a) = (26. * (i as f32 + 0.5).sqrt(), i as f32 * 2.399_963);
                (r * a.cos(), r * a.sin())
            })
            .collect();
        let mut s = Sim::new(at, (1..n).map(|i| (i, i / 7)).collect());
        let t = Instant::now();
        for _ in 0..10 {
            s.step()
        }
        let ms = t.elapsed().as_millis() / 10;
        eprintln!("a step of 5000 notes: {ms} ms");
        assert!(ms < 200, "{ms} ms");
    }
}
