//! a colour, the ways to write it down and to read it, and how well two of them can be told apart
use serde::{Deserialize, Serialize};

use crate::names::NAMES;

type Three = [f64; 3];

/// red, green and blue as they go to the screen (sRGB), from 0 to 1
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub struct Colour(pub Three);

impl From<Colour> for String {
    fn from(c: Colour) -> String {
        c.hex()
    }
}
impl From<String> for Colour {
    fn from(s: String) -> Colour {
        read(&s).unwrap_or_default()
    }
}
impl From<[u8; 3]> for Colour {
    fn from(v: [u8; 3]) -> Colour {
        Colour(v.map(|x| x as f64 / 255.))
    }
}

/// the ways a colour is written, in the order of the list
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Form {
    #[default]
    Hex,
    Rgb,
    Hsl,
    Hsv,
    Hwb,
    Cmyk,
    Oklch,
    Oklab,
    Lch,
    Lab,
    Xyz,
    Vec3,
}

pub const FORMS: [(Form, &str); 12] = [
    (Form::Hex, "hex"),
    (Form::Rgb, "rgb"),
    (Form::Hsl, "hsl"),
    (Form::Hsv, "hsv"),
    (Form::Cmyk, "cmyk"),
    (Form::Oklch, "oklch"),
    (Form::Oklab, "oklab"),
    (Form::Lch, "lch"),
    (Form::Lab, "lab"),
    (Form::Hwb, "hwb"),
    (Form::Xyz, "xyz"),
    (Form::Vec3, "vec3"),
];

impl Form {
    pub fn named(n: &str) -> Option<Form> {
        FORMS
            .iter()
            .find(|f| f.1.eq_ignore_ascii_case(n))
            .map(|f| f.0)
    }
    pub fn name(self) -> &'static str {
        FORMS.iter().find(|f| f.0 == self).map_or("hex", |f| f.1)
    }
}

/// a number without zeros at its end
fn num(x: f64, digits: usize) -> String {
    let s = format!("{x:.digits$}");
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        &s
    };
    if s == "-0" { "0".into() } else { s.into() }
}

fn times(m: &[Three; 3], v: Three) -> Three {
    m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
}

/// light adds up, what goes to the screen does not
fn linear(c: Three) -> Three {
    c.map(|x| {
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    })
}
fn bent(c: Three) -> Three {
    c.map(|x| {
        if x <= 0.0031308 {
            x * 12.92
        } else {
            1.055 * x.powf(1. / 2.4) - 0.055
        }
    })
}

// the numbers of https://www.w3.org/TR/css-color-4/#color-conversion-code
const TO_XYZ: [Three; 3] = [
    [506752. / 1228815., 87881. / 245763., 12673. / 70218.],
    [87098. / 409605., 175762. / 245763., 12673. / 175545.],
    [7918. / 409605., 87881. / 737289., 1001167. / 1053270.],
];
const OF_XYZ: [Three; 3] = [
    [12831. / 3959., -329. / 214., -1974. / 3959.],
    [-851781. / 878810., 1648619. / 878810., 36519. / 878810.],
    [705. / 12673., -2585. / 12673., 705. / 667.],
];
/// from the daylight of screens to that of paper, and back
const TO_D50: [Three; 3] = [
    [
        1.0479297925449969,
        0.022946870601609652,
        -0.05019226628920524,
    ],
    [
        0.02962780877005599,
        0.9904344267538799,
        -0.017073799063418826,
    ],
    [
        -0.009243040646204504,
        0.015055191490298152,
        0.7518742814281371,
    ],
];
const OF_D50: [Three; 3] = [
    [0.955473421488075, -0.02309845494876471, 0.06325924320057072],
    [
        -0.0283697093338637,
        1.0099953980813041,
        0.021041441191917323,
    ],
    [
        0.012314014864481998,
        -0.020507649298898964,
        1.330365926242124,
    ],
];
const D50: Three = [0.3457 / 0.3585, 1., (1. - 0.3457 - 0.3585) / 0.3585];

// https://bottosson.github.io/posts/oklab
const TO_LMS: [Three; 3] = [
    [0.4122214708, 0.5363325363, 0.0514459929],
    [0.2119034982, 0.6806995451, 0.1073969566],
    [0.0883024619, 0.2817188376, 0.6299787005],
];
const TO_LAB: [Three; 3] = [
    [0.2104542553, 0.7936177850, -0.0040720468],
    [1.9779984951, -2.4285922050, 0.4505937099],
    [0.0259040371, 0.7827717662, -0.8086757660],
];
const OF_LAB: [Three; 3] = [
    [1., 0.3963377774, 0.2158037573],
    [1., -0.1055613458, -0.0638541728],
    [1., -0.0894841775, -1.2914855480],
];
const OF_LMS: [Three; 3] = [
    [4.0767416621, -3.3077115913, 0.2309699292],
    [-1.2684380046, 2.6097574011, -0.3413193965],
    [-0.0041960863, -0.7034186147, 1.7076147010],
];

/// two sides of a square as how far and which way, in degrees
fn round([l, a, b]: Three) -> Three {
    [l, a.hypot(b), b.atan2(a).to_degrees().rem_euclid(360.)]
}
fn square([l, c, h]: Three) -> Three {
    let h = h.to_radians();
    [l, c * h.cos(), c * h.sin()]
}

impl Colour {
    pub fn hex(self) -> String {
        let [r, g, b] = self.bytes();
        format!("#{r:02x}{g:02x}{b:02x}")
    }
    pub fn bytes(self) -> [u8; 3] {
        self.0.map(|x| (x.clamp(0., 1.) * 255.).round() as u8)
    }
    /// as a screen shows it
    pub fn whole(self) -> Colour {
        self.bytes().into()
    }

    /// hue in degrees, the greatest and the smallest part
    fn hue(self) -> Three {
        let [r, g, b] = self.0;
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let d = max - min;
        let h = if d < 1e-9 {
            0.
        } else if max == r {
            (g - b) / d
        } else if max == g {
            (b - r) / d + 2.
        } else {
            (r - g) / d + 4.
        };
        [(h * 60.).rem_euclid(360.), max, min]
    }
    pub fn hsl(self) -> Three {
        let [h, max, min] = self.hue();
        let l = (max + min) / 2.;
        let s = if max - min < 1e-9 {
            0.
        } else {
            (max - l) / l.min(1. - l)
        };
        [h, s * 100., l * 100.]
    }
    pub fn of_hsl([h, s, l]: Three) -> Colour {
        let (s, l) = (s / 100., l / 100.);
        let a = s * l.min(1. - l);
        Colour([0., 8., 4.].map(|n| {
            let k = (n + h.rem_euclid(360.) / 30.) % 12.;
            l - a * (k - 3.).min(9. - k).clamp(-1., 1.)
        }))
    }
    pub fn hsv(self) -> Three {
        let [h, max, min] = self.hue();
        let s = if max < 1e-9 { 0. } else { (max - min) / max };
        [h, s * 100., max * 100.]
    }
    pub fn of_hsv([h, s, v]: Three) -> Colour {
        let (s, v) = (s / 100., v / 100.);
        Colour([5., 3., 1.].map(|n| {
            let k = (n + h.rem_euclid(360.) / 60.) % 6.;
            v - v * s * k.min(4. - k).clamp(0., 1.)
        }))
    }
    fn hwb(self) -> Three {
        let [h, max, min] = self.hue();
        [h, min * 100., (1. - max) * 100.]
    }
    fn of_hwb([h, w, b]: Three) -> Colour {
        let (w, b) = (w / 100., b / 100.);
        if w + b >= 1. {
            return Colour([w / (w + b); 3]);
        }
        Colour(
            Colour::of_hsv([h, 100., 100.])
                .0
                .map(|x| x * (1. - w - b) + w),
        )
    }
    fn cmyk(self) -> [f64; 4] {
        let [_, max, _] = self.hue();
        if max < 1e-9 {
            return [0., 0., 0., 100.];
        }
        let [c, m, y] = self.0.map(|x| (max - x) / max * 100.);
        [c, m, y, (1. - max) * 100.]
    }
    fn of_cmyk([c, m, y, k]: [f64; 4]) -> Colour {
        Colour([c, m, y].map(|x| (1. - x / 100.) * (1. - k / 100.)))
    }

    /// light 0 to 1, then green to red and blue to yellow
    pub fn oklab(self) -> Three {
        times(&TO_LAB, times(&TO_LMS, linear(self.0)).map(f64::cbrt))
    }
    fn of_oklab(v: Three) -> Colour {
        Colour(bent(times(&OF_LMS, times(&OF_LAB, v).map(|x| x * x * x))))
    }
    pub fn oklch(self) -> Three {
        round(self.oklab())
    }
    /// the nearest that a screen can show: less colourful until it fits, the hue and the light stay
    pub fn of_oklch([l, c, h]: Three) -> Colour {
        if l <= 0. || l >= 1. {
            return Colour([l.clamp(0., 1.); 3]);
        }
        let at = |c: f64| Colour::of_oklab(square([l, c, h]));
        let mut c = c.max(0.);
        if !at(c).fits() {
            let mut low = 0.;
            for _ in 0..24 {
                let mid = (low + c) / 2.;
                if at(mid).fits() { low = mid } else { c = mid }
            }
            c = low
        }
        Colour(at(c).0.map(|x| x.clamp(0., 1.)))
    }
    /// whether a screen can show it. What is less than half a step away is only rounding, near black it soon is that much
    fn fits(self) -> bool {
        self.0.iter().all(|x| (-0.0019..=1.0019).contains(x))
    }
    fn xyz(self) -> Three {
        times(&TO_XYZ, linear(self.0))
    }
    fn of_xyz(v: Three) -> Colour {
        Colour(bent(times(&OF_XYZ, v))).near()
    }
    fn lab(self) -> Three {
        let v = times(&TO_D50, self.xyz());
        let [x, y, z] = [0, 1, 2].map(|i| {
            let x: f64 = v[i] / D50[i];
            if x > 216. / 24389. {
                x.cbrt()
            } else {
                (24389. / 27. * x + 16.) / 116.
            }
        });
        [116. * y - 16., 500. * (x - y), 200. * (y - z)]
    }
    fn of_lab([l, a, b]: Three) -> Colour {
        let y = (l + 16.) / 116.;
        let f = [y + a / 500., y, y - b / 200.];
        let v = [0, 1, 2].map(|i| {
            let x = f[i];
            D50[i]
                * if x * x * x > 216. / 24389. {
                    x * x * x
                } else {
                    (116. * x - 16.) * 27. / 24389.
                }
        });
        Colour::of_xyz(times(&OF_D50, v))
    }
    /// brought back to what a screen can show, when it is not
    fn near(self) -> Colour {
        if self.fits() {
            Colour(self.0.map(|x| x.clamp(0., 1.)))
        } else {
            Colour::of_oklch(self.oklch())
        }
    }

    /// with as many digits as it takes: each of the 16.7 million colours comes back the same from every form
    pub fn write(self, f: Form) -> String {
        // a full turn is none, and a grey has no hue
        let turn = |h: f64, digits: usize| match num(h, digits) {
            h if h == "360" => "0".into(),
            h => h,
        };
        let hue = |h: f64| turn(h, 1);
        // far from the middle a tenth of a degree is another colour
        let fine = |h: f64, some: bool| {
            if some { turn(h, 2) } else { "0".into() }
        };
        match f {
            Form::Hex => self.hex(),
            Form::Rgb => {
                let [r, g, b] = self.bytes();
                format!("rgb({r}, {g}, {b})")
            }
            Form::Hsl => {
                let [h, s, l] = self.hsl();
                format!("hsl({}, {}%, {}%)", hue(h), num(s, 1), num(l, 1))
            }
            Form::Hsv => {
                let [h, s, v] = self.hsv();
                format!("hsv({}, {}%, {}%)", hue(h), num(s, 1), num(v, 1))
            }
            Form::Hwb => {
                let [h, w, b] = self.hwb();
                format!("hwb({} {}% {}%)", hue(h), num(w, 1), num(b, 1))
            }
            Form::Cmyk => {
                let [c, m, y, k] = self.cmyk().map(|x| num(x, 1));
                format!("cmyk({c}%, {m}%, {y}%, {k}%)")
            }
            Form::Oklch => {
                let [l, c, h] = self.oklch();
                format!(
                    "oklch({}% {} {})",
                    num(l * 100., 2),
                    num(c, 5),
                    fine(h, c >= 5e-5)
                )
            }
            Form::Oklab => {
                let [l, a, b] = self.oklab();
                format!("oklab({}% {} {})", num(l * 100., 2), num(a, 5), num(b, 5))
            }
            Form::Lch => {
                let [l, c, h] = round(self.lab());
                format!("lch({}% {} {})", num(l, 2), num(c, 2), fine(h, c >= 5e-3))
            }
            Form::Lab => {
                let [l, a, b] = self.lab();
                format!("lab({}% {} {})", num(l, 2), num(a, 2), num(b, 2))
            }
            Form::Xyz => {
                let [x, y, z] = self.xyz().map(|x| num(x, 5));
                format!("color(xyz {x} {y} {z})")
            }
            Form::Vec3 => {
                let [r, g, b] = self.0.map(|x| format!("{x:.3}"));
                format!("vec3({r}, {g}, {b})")
            }
        }
    }

    /// the name of CSS that comes closest, and whether it is just that
    pub fn name(self) -> (&'static str, bool) {
        let (me, mine) = (self.bytes(), self.oklab());
        let far = |x: u32| {
            let o = whole(x).oklab();
            (0..3).map(|i| (o[i] - mine[i]).powi(2)).sum::<f64>()
        };
        NAMES
            .iter()
            .min_by(|a, b| far(a.1).total_cmp(&far(b.1)))
            .map(|n| (n.0, whole(n.1).bytes() == me))
            .unwrap()
    }

    /// how much light there is in it, as WCAG counts
    fn light(self) -> f64 {
        TO_XYZ[1]
            .iter()
            .zip(linear(self.whole().0))
            .map(|(k, x)| k * x)
            .sum()
    }
    /// black or white, whichever can be read on it
    pub fn ink(self) -> Colour {
        let (b, w) = (Colour([0.; 3]), Colour([1.; 3]));
        if contrast(self, w) >= contrast(self, b) {
            w
        } else {
            b
        }
    }
    /// the nearest one, lighter or darker, that has this contrast on `with`
    pub fn until(self, with: Colour, want: f64) -> Option<Colour> {
        if contrast(self, with) >= want {
            return Some(self.whole());
        }
        let [l, c, h] = self.oklch();
        (1..=250).find_map(|i| {
            [l + i as f64 / 250., l - i as f64 / 250.]
                .into_iter()
                .filter(|l| (-0.004..=1.004).contains(l))
                .map(|l| Colour::of_oklch([l, c, h]).whole())
                .find(|x| contrast(*x, with) >= want)
        })
    }
}

fn whole(x: u32) -> Colour {
    [(x >> 16) as u8, (x >> 8) as u8, x as u8].into()
}

/// WCAG 2: from 1, the same, to 21, black on white
pub fn contrast(a: Colour, b: Colour) -> f64 {
    let (a, b) = (a.light(), b.light());
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
/// never rounded up: 4.499 is not 4.5
pub fn ratio(x: f64) -> String {
    format!("{:.2}", (x * 100. + 1e-9).floor() / 100.)
}
/// what WCAG 2 wants: for what, its level, how much
pub const LEVELS: [(&str, &str, f64); 5] = [
    ("text", "AA", 4.5),
    ("large text", "AA", 3.),
    ("icons and controls", "AA", 3.),
    ("text", "AAA", 7.),
    ("large text", "AAA", 4.5),
];

/// what somebody typed or copied: any of the forms above, a name of CSS, or three numbers. How much shines through is left out
pub fn read(t: &str) -> Option<Colour> {
    let t = t
        .trim()
        .trim_end_matches(';')
        .trim_matches(['"', '\'', '`'])
        .trim()
        .to_lowercase();
    if let Some(n) = NAMES.iter().find(|n| n.0 == t) {
        return Some(whole(n.1));
    }
    if let Some(c) = of_hex(&t) {
        return Some(c);
    }
    let (f, rest) = match t.split_once('(') {
        Some((f, r)) => (f.trim(), r.strip_suffix(')')?),
        None if t.starts_with(|c: char| c.is_ascii_digit() || c == '.') => ("rgb", t.as_str()),
        None => return None,
    };
    let mut words = rest
        .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
        .filter(|w| !w.is_empty());
    let space = if f == "color" { words.next()? } else { "" };
    // a number, and whether it is a part of a hundred
    let v = words
        .map(|w| {
            let (n, k) = [
                ("%", 1.),
                ("deg", 1.),
                ("grad", 0.9),
                ("rad", 180. / std::f64::consts::PI),
                ("turn", 360.),
            ]
            .into_iter()
            .find_map(|(u, k)| Some((w.strip_suffix(u)?, k)))
            .unwrap_or((w, 1.));
            let x = if n == "none" {
                0.
            } else {
                n.parse::<f64>().ok().filter(|x| x.is_finite())?
            };
            Some((x * k, w.ends_with('%')))
        })
        .collect::<Option<Vec<_>>>()?;
    let most = if f == "cmyk" || f == "device-cmyk" {
        4
    } else {
        3
    };
    if v.len() < most || v.len() > most + 1 {
        return None;
    }
    // `full`: what a hundred percent are, `plain`: what a number without them is in the same measure
    let part = |i: usize, full: f64, plain: f64| {
        let (x, p) = v[i];
        if p { x / 100. * full } else { x * plain }
    };
    let bound = |c: Colour| Colour(c.0.map(|x| x.clamp(0., 1.)));
    let hundred = |i: usize| part(i, 100., 1.).clamp(0., 100.);
    Some(match f {
        "rgb" | "rgba" => bound(Colour([0, 1, 2].map(|i| part(i, 1., 1. / 255.)))),
        "vec3" | "vec4" => bound(Colour([0, 1, 2].map(|i| part(i, 1., 1.)))),
        "hsl" | "hsla" => bound(Colour::of_hsl([v[0].0, hundred(1), hundred(2)])),
        "hsv" | "hsb" | "hsva" => bound(Colour::of_hsv([v[0].0, hundred(1), hundred(2)])),
        "hwb" => bound(Colour::of_hwb([v[0].0, hundred(1), hundred(2)])),
        // numbers without percent go to one in CSS, to a hundred everywhere else
        "cmyk" | "device-cmyk" => {
            let k = if v.iter().take(4).all(|x| !x.1 && x.0 <= 1.) {
                100.
            } else {
                1.
            };
            bound(Colour::of_cmyk(
                [0, 1, 2, 3].map(|i| part(i, 100., k).clamp(0., 100.)),
            ))
        }
        "oklch" => Colour::of_oklch([part(0, 1., 1.), part(1, 0.4, 1.), v[2].0]),
        "oklab" => Colour::of_oklch(round([part(0, 1., 1.), part(1, 0.4, 1.), part(2, 0.4, 1.)])),
        "lab" => Colour::of_lab([hundred(0), part(1, 125., 1.), part(2, 125., 1.)]),
        "lch" => Colour::of_lab(square([hundred(0), part(1, 150., 1.), v[2].0])),
        "color" => {
            let c = [0, 1, 2].map(|i| part(i, 1., 1.));
            match space {
                "srgb" => bound(Colour(c)),
                "srgb-linear" => bound(Colour(bent(c))),
                "xyz" | "xyz-d65" => Colour::of_xyz(c),
                "xyz-d50" => Colour::of_xyz(times(&OF_D50, c)),
                _ => return None,
            }
        }
        _ => return None,
    })
}

fn of_hex(t: &str) -> Option<Colour> {
    let h = t
        .strip_prefix('#')
        .or_else(|| t.strip_prefix("0x"))
        .unwrap_or(t);
    if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let x = u32::from_str_radix(h, 16).ok()?;
    match h.len() {
        6 => Some(whole(x)),
        8 => Some(whole(x >> 8)),
        3 | 4 => {
            let x = if h.len() == 4 { x >> 4 } else { x };
            Some(
                [
                    (x >> 8) as u8 * 17,
                    (x >> 4 & 15) as u8 * 17,
                    (x & 15) as u8 * 17,
                ]
                .into(),
            )
        }
        _ => None,
    }
}

/// what the sliders change
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Model {
    Rgb,
    #[default]
    Hsl,
    Hsv,
    Oklch,
}
pub const MODELS: [(Model, &str); 4] = [
    (Model::Rgb, "rgb"),
    (Model::Hsl, "hsl"),
    (Model::Hsv, "hsv"),
    (Model::Oklch, "oklch"),
];
/// one slider: its name, where it ends, one step of the wheel, digits behind the point
pub struct Part(pub &'static str, pub f64, pub f64, pub usize);

impl Model {
    pub fn parts(self) -> [Part; 3] {
        match self {
            Model::Rgb => ["red", "green", "blue"].map(|n| Part(n, 255., 1., 0)),
            Model::Hsl => [
                Part("hue", 360., 1., 0),
                Part("saturation", 100., 1., 0),
                Part("lightness", 100., 1., 0),
            ],
            Model::Hsv => [
                Part("hue", 360., 1., 0),
                Part("saturation", 100., 1., 0),
                Part("value", 100., 1., 0),
            ],
            Model::Oklch => [
                Part("lightness", 1., 0.01, 3),
                Part("chroma", 0.33, 0.005, 3),
                Part("hue", 360., 1., 0),
            ],
        }
    }
    pub fn of(self, c: Colour) -> Three {
        match self {
            Model::Rgb => c.0.map(|x| x * 255.),
            Model::Hsl => c.hsl(),
            Model::Hsv => c.hsv(),
            Model::Oklch => c.oklch(),
        }
    }
    pub fn colour(self, v: Three) -> Colour {
        match self {
            Model::Rgb => Colour(v.map(|x| x / 255.)),
            Model::Hsl => Colour::of_hsl(v),
            Model::Hsv => Colour::of_hsv(v),
            Model::Oklch => Colour::of_oklch(v),
        }
    }
}

/// what goes with it: families of colours made from one
pub fn kin(c: Colour) -> Vec<(&'static str, Vec<Colour>)> {
    let [l, k, h] = c.oklch();
    let turned = |v: &[f64]| {
        v.iter()
            .map(|d| Colour::of_oklch([l, k, h + d]).whole())
            .collect()
    };
    vec![
        (
            "lighter and darker",
            [0.96, 0.89, 0.81, 0.72, 0.63, 0.54, 0.45, 0.36, 0.27]
                .map(|l| Colour::of_oklch([l, k, h]).whole())
                .into(),
        ),
        (
            "greyer",
            [1., 0.8, 0.6, 0.4, 0.2, 0.]
                .map(|x| Colour::of_oklch([l, k * x, h]).whole())
                .into(),
        ),
        ("neighbours", turned(&[-60., -30., 0., 30., 60.])),
        ("opposite", turned(&[0., 150., 180., 210.])),
        ("three", turned(&[0., 120., 240.])),
        ("four", turned(&[0., 90., 180., 270.])),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> impl Iterator<Item = [u8; 3]> {
        const S: [u8; 14] = [0, 1, 2, 9, 17, 51, 77, 100, 127, 128, 178, 200, 254, 255];
        S.into_iter()
            .flat_map(|r| S.into_iter().flat_map(move |g| S.map(|b| [r, g, b])))
    }

    #[test]
    fn what_is_written_can_be_read_again() {
        for v in all() {
            let c = Colour::from(v);
            for (f, n) in FORMS {
                let t = c.write(f);
                assert_eq!(read(&t).map(Colour::bytes), Some(v), "{n}: {t}")
            }
            for (m, n) in MODELS {
                assert_eq!(m.colour(m.of(c)).bytes(), v, "{n}")
            }
        }
    }

    #[test]
    fn as_others_write_it() {
        // the numbers of the CSS specification and of browsers
        let c = |t| read(t).unwrap();
        for (f, t) in [
            (Form::Hex, "#663399"),
            (Form::Rgb, "rgb(102, 51, 153)"),
            (Form::Hsl, "hsl(270, 50%, 40%)"),
            (Form::Hsv, "hsv(270, 66.7%, 60%)"),
            (Form::Hwb, "hwb(270 20% 40%)"),
            (Form::Cmyk, "cmyk(33.3%, 66.7%, 0%, 40%)"),
            (Form::Oklch, "oklch(44.03% 0.1603 303.37)"),
            (Form::Lab, "lab(32.39% 38.42 -47.69)"),
            (Form::Vec3, "vec3(0.400, 0.200, 0.600)"),
        ] {
            assert_eq!(c("rebeccapurple").write(f), t)
        }
        assert_eq!(c("red").write(Form::Oklch), "oklch(62.8% 0.25768 29.23)");
        assert_eq!(c("red").write(Form::Lab), "lab(54.29% 80.8 69.89)");
        assert_eq!(c("white").write(Form::Oklch), "oklch(100% 0 0)");
        assert_eq!(c("white").write(Form::Lab), "lab(100% 0 0)");
        assert_eq!(c("white").write(Form::Xyz), "color(xyz 0.95046 1 1.08906)");
        assert_eq!(c("black").write(Form::Cmyk), "cmyk(0%, 0%, 0%, 100%)");
        assert_eq!(c("grey").write(Form::Hsl), "hsl(0, 0%, 50.2%)");
    }

    #[test]
    fn as_people_type_it() {
        for (t, h) in [
            (" #F80 ", "#ff8800"),
            ("ff8800", "#ff8800"),
            ("0xFF8800", "#ff8800"),
            ("#ff880080", "#ff8800"),
            ("#f808", "#ff8800"),
            ("Coral;", "#ff7f50"),
            ("'#ff8800'", "#ff8800"),
            ("255, 136, 0", "#ff8800"),
            ("255 136 0", "#ff8800"),
            ("rgba(255 136 0 / 50%)", "#ff8800"),
            ("rgb(100%, 0%, 300%)", "#ff00ff"),
            ("hsl(0.5turn 100% 50%)", "#00ffff"),
            ("hsl(-120, 100, 50)", "#0000ff"),
            ("hsb(120deg, 100%, 100%)", "#00ff00"),
            ("cmyk(0, 100, 100, 0)", "#ff0000"),
            ("device-cmyk(0 1 1 0)", "#ff0000"),
            ("oklch(0.6279 0.2577 29.23)", "#ff0000"),
            ("oklch(1 none none)", "#ffffff"),
            ("color(srgb 1 0.5 0)", "#ff8000"),
        ] {
            assert_eq!(read(t).map(Colour::hex).as_deref(), Some(h), "{t}")
        }
        for t in [
            "",
            "#",
            "#12",
            "#12345",
            "#gggggg",
            "hello",
            "rgb(1, 2)",
            "rgb(1, 2, x)",
            "rgb(1,2,3",
            "rgb(1 2 3 4 5)",
            "hsl(nan 1% 1%)",
            "vec3(inf, 0, 0)",
            "color(p3 1 0 0)",
            "url(1 2 3)",
            "é",
            "#é1",
            "1",
        ] {
            assert_eq!(read(t), None, "{t}")
        }
    }

    #[test]
    fn what_a_screen_cannot_show_comes_near() {
        // more colourful than any screen: the hue and the light stay
        let want = [0.7, 0.4, 150.];
        let [l, c, h] = Colour::of_oklch(want).oklch();
        assert!((l - 0.7).abs() < 0.002 && (h - 150.).abs() < 0.5 && c > 0.15 && c < 0.4);
        assert!(read("lab(50% 200 200)").unwrap().fits());
        for c in kin(whole(0xff8800)) {
            assert!(c.1.iter().all(|c| c.fits()), "{}", c.0)
        }
        assert_eq!(kin(whole(0xff8800))[4].1[0].hex(), "#ff8800")
    }

    #[test]
    fn names() {
        assert_eq!(whole(0xff7f50).name(), ("coral", true));
        assert_eq!(whole(0xff7f51).name(), ("coral", false));
        assert_eq!(NAMES.len(), 148)
    }

    #[test]
    fn contrast_of_wcag() {
        let (b, w) = (whole(0), whole(0xffffff));
        assert_eq!(ratio(contrast(b, w)), "21.00");
        assert_eq!(ratio(contrast(w, w)), "1.00");
        // the grey that just passes on white, and the one that just does not
        assert_eq!(ratio(contrast(whole(0x767676), w)), "4.54");
        assert_eq!(ratio(contrast(whole(0x777777), w)), "4.47");
        assert_eq!(contrast(w, whole(0x777777)), contrast(whole(0x777777), w));
        assert_eq!(ratio(4.4999), "4.49");
        assert_eq!((w.ink(), b.ink()), (b, w));
        for (c, on) in [
            (0xffb0a0, 0xffffff),
            (0x203040, 0x000000),
            (0x808080, 0x7f7f7f),
        ] {
            for want in [3., 4.5] {
                let x = whole(c).until(whole(on), want).unwrap();
                assert!(contrast(x, whole(on)) >= want);
                // as little as it takes
                assert!(contrast(x, whole(on)) < want + 0.35, "{}", x.hex())
            }
        }
        assert_eq!(whole(0x808080).until(whole(0x777777), 7.), None)
    }
}
