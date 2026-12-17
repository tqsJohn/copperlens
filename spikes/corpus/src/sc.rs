//! S-C probes (TASK-003) for the i64 engine (N = 64), handed to i_overlay as
//! raw contours (what E6 polygons and G36 regions emit).
//!
//! - Range probes place exact geometry (axis-aligned and 45-degree edges,
//!   every crossing on an integer point) at and beyond the documented
//!   coordinate range `-2^(N-2)..=2^(N-2)-1` (i_overlay core/integer.rs;
//!   i_float `IntPoint::is_in_safe_range` is the open interval). They carry
//!   their exact results for Union, Difference and Simplify(subject), so a
//!   correct engine must reproduce them vertex for vertex.
//! - Degenerate probes are Gerber-like inputs (zero-length D01, C,0 and 2 nm
//!   capsules, regions with < 3 points or zero area, bowtie and self-touching
//!   contours, repeated points, coincident cut-ins, duplicate contours under
//!   LPC, sub-micron gaps, empty input). Their geometry is exact as well, so
//!   the result at x1 must equal the 2^20-scaled reference after scaling
//!   back; they also carry analytic doubled areas.
//! - ABSOLUTE probes are adversarial inputs for `Precision::ABSOLUTE` whose
//!   crossings are deliberately not on integer points (near-concurrent
//!   bundles, a 45-degree grid with half-integer crossings, 1-3 unit strips).
//!
//! Degenerate and ABSOLUTE probes use nanometre coordinates around the S-A
//! origin offset (x + 0.3 m, y - 0.3 m) multiplied by SCALE_S; range probes
//! are in engine units and ignore SCALE_S.

use crate::sa::ORIGIN_OFFSET_NM;
use i_overlay::i_float::int::point::IntPoint;
use i_overlay::i_shape::int::shape::{IntContour, IntShapes};

/// Engine bits (i64).
pub const N_BITS: u32 = 64;
/// Exponent of the documented bound: |x| < 2^(N-2).
pub const LEGAL_EXP: u32 = N_BITS - 2;
/// Side of the corner squares (and diamond radius) of the range probes.
pub const CORNER_L: i64 = 1 << 40;
/// Unit of the degenerate probes before SCALE_S: 100 um.
pub const W: i64 = 100_000;
/// Octagon radius and half side of the degenerate probes (tan 22.5 deg ~ 0.4142).
pub const OCT_R: i64 = 100_000;
pub const OCT_H: i64 = 41_420;

type C = IntContour<i64>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Probe {
    BoundMax,
    BoundMin,
    JustOutside,
    IMin,
    IMax,
    Span2N1,
    ZeroLengthD01,
    ZeroWidthCapsule,
    RegionLt3Points,
    ZeroAreaRegion,
    Bowtie,
    DuplicatePoints,
    CoincidentCutIn,
    LpcDuplicateContour,
    SubMicronGap,
    Empty,
    AbsNearConcurrentBundle,
    AbsHalfIntegerGrid45,
    AbsThinStrip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeFamily {
    Range,
    Degenerate,
    Absolute,
}

impl Probe {
    pub const ALL: [Probe; 19] = [
        Probe::BoundMax,
        Probe::BoundMin,
        Probe::JustOutside,
        Probe::IMin,
        Probe::IMax,
        Probe::Span2N1,
        Probe::ZeroLengthD01,
        Probe::ZeroWidthCapsule,
        Probe::RegionLt3Points,
        Probe::ZeroAreaRegion,
        Probe::Bowtie,
        Probe::DuplicatePoints,
        Probe::CoincidentCutIn,
        Probe::LpcDuplicateContour,
        Probe::SubMicronGap,
        Probe::Empty,
        Probe::AbsNearConcurrentBundle,
        Probe::AbsHalfIntegerGrid45,
        Probe::AbsThinStrip,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Probe::BoundMax => "BoundMax",
            Probe::BoundMin => "BoundMin",
            Probe::JustOutside => "JustOutside",
            Probe::IMin => "IMin",
            Probe::IMax => "IMax",
            Probe::Span2N1 => "Span2N1",
            Probe::ZeroLengthD01 => "ZeroLengthD01",
            Probe::ZeroWidthCapsule => "ZeroWidthCapsule",
            Probe::RegionLt3Points => "RegionLt3Points",
            Probe::ZeroAreaRegion => "ZeroAreaRegion",
            Probe::Bowtie => "Bowtie",
            Probe::DuplicatePoints => "DuplicatePoints",
            Probe::CoincidentCutIn => "CoincidentCutIn",
            Probe::LpcDuplicateContour => "LpcDuplicateContour",
            Probe::SubMicronGap => "SubMicronGap",
            Probe::Empty => "Empty",
            Probe::AbsNearConcurrentBundle => "AbsNearConcurrentBundle",
            Probe::AbsHalfIntegerGrid45 => "AbsHalfIntegerGrid45",
            Probe::AbsThinStrip => "AbsThinStrip",
        }
    }

    pub fn from_name(name: &str) -> Option<Probe> {
        Self::ALL.into_iter().find(|p| p.name() == name)
    }

    pub fn family(self) -> ProbeFamily {
        match self {
            Probe::BoundMax
            | Probe::BoundMin
            | Probe::JustOutside
            | Probe::IMin
            | Probe::IMax
            | Probe::Span2N1 => ProbeFamily::Range,
            Probe::AbsNearConcurrentBundle | Probe::AbsHalfIntegerGrid45 | Probe::AbsThinStrip => {
                ProbeFamily::Absolute
            }
            _ => ProbeFamily::Degenerate,
        }
    }

    /// Size used in the main matrix (ABSOLUTE probes only; 0 otherwise).
    pub fn default_size(self) -> usize {
        match self {
            Probe::AbsNearConcurrentBundle => 32,
            Probe::AbsHalfIntegerGrid45 => 8,
            Probe::AbsThinStrip => 8,
            _ => 0,
        }
    }

    /// Sizes of the ABSOLUTE sweep (every build, entry and strategy).
    pub fn sweep_sizes(self) -> &'static [usize] {
        match self {
            Probe::AbsNearConcurrentBundle => &[8, 16, 32, 64, 128],
            Probe::AbsHalfIntegerGrid45 => &[2, 4, 8, 16, 32],
            Probe::AbsThinStrip => &[4, 8, 16, 32, 64],
            _ => &[],
        }
    }

    /// Larger sizes of the release-only scan (Union, Strategy::Auto, HIGH and
    /// ABSOLUTE): bundles of 150-800 strips in steps of 25, where single
    /// rounds are still cheap enough to watch the repair loop converge.
    pub fn scan_sizes(self) -> Vec<usize> {
        match self {
            Probe::AbsNearConcurrentBundle => (150..=800).step_by(25).collect(),
            Probe::AbsHalfIntegerGrid45 => vec![64, 128, 256],
            Probe::AbsThinStrip => vec![128, 256, 512],
            _ => Vec::new(),
        }
    }
}

/// Exact results of a range probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expected {
    pub union: IntShapes<i64>,
    pub difference: IntShapes<i64>,
    /// Simplify of the subject alone.
    pub simplify: IntShapes<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeInput {
    pub probe: Probe,
    pub subject: Vec<C>,
    pub clip: Vec<C>,
    /// Exact results (range probes).
    pub expected: Option<Expected>,
    /// Analytic doubled areas of Union, Difference and Simplify(subject).
    pub expected_area2: Option<[i128; 3]>,
    /// Narrowest designed gap or width, engine units.
    pub min_feature: Option<i64>,
    /// Bound exponent the probe was built for (range probes; LEGAL_EXP otherwise).
    pub bound_exp: u32,
    /// Sweep size (ABSOLUTE probes; 0 otherwise).
    pub size: usize,
    pub note: &'static str,
}

impl ProbeInput {
    /// Smallest and largest coordinate over all contours.
    pub fn coord_range(&self) -> Option<(i64, i64)> {
        let mut it = self.subject.iter().chain(&self.clip).flatten();
        let first = it.next()?;
        let mut r = (first.x.min(first.y), first.x.max(first.y));
        for p in it {
            r = (r.0.min(p.x).min(p.y), r.1.max(p.x).max(p.y));
        }
        Some(r)
    }

    /// All coordinates inside `bound_min(e)..=bound_max(e)` (true when empty).
    pub fn in_bound(&self, e: u32) -> bool {
        self.coord_range()
            .is_none_or(|(lo, hi)| lo >= bound_min(e) && hi <= bound_max(e))
    }
}

/// Largest coordinate of the probes at bound exponent `e`: 2^62 - 1 for the
/// documented closed interval, 2^e for a tightened bound |x| <= 2^e.
pub fn bound_max(e: u32) -> i64 {
    if e == LEGAL_EXP {
        i64::MAX >> 1
    } else {
        1i64 << e
    }
}

/// Smallest coordinate of the probes at bound exponent `e`: -2^e.
pub fn bound_min(e: u32) -> i64 {
    -(1i64 << e)
}

fn pt(x: i64, y: i64) -> IntPoint<i64> {
    IntPoint::new(x, y)
}

fn poly(pts: &[(i64, i64)]) -> C {
    pts.iter().map(|&(x, y)| pt(x, y)).collect()
}

/// Counter-clockwise rectangle.
pub fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> C {
    poly(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
}

/// Twice the signed area (shoelace in i128, relative to the first vertex so
/// that contours anywhere in the i64 plane do not overflow).
pub fn area2(c: &[IntPoint<i64>]) -> i128 {
    let Some(o) = c.first() else { return 0 };
    let rel = |p: &IntPoint<i64>| (p.x as i128 - o.x as i128, p.y as i128 - o.y as i128);
    let n = c.len();
    (0..n)
        .map(|i| {
            let (a, b) = (rel(&c[i]), rel(&c[(i + 1) % n]));
            a.0 * b.1 - b.0 * a.1
        })
        .sum()
}

// ------------------------------------------------------------ range probes

struct Parts {
    subject: Vec<C>,
    clip: Vec<C>,
    union: IntShapes<i64>,
    difference: IntShapes<i64>,
    simplify: IntShapes<i64>,
}

impl Parts {
    fn new() -> Self {
        Self {
            subject: Vec::new(),
            clip: Vec::new(),
            union: Vec::new(),
            difference: Vec::new(),
            simplify: Vec::new(),
        }
    }

    /// Square A (subject) with one corner at `c` and a diamond D (clip)
    /// centred on the opposite corner of A with radius L; D passes through
    /// the two other corners of A. `max` = true: A extends toward -x, -y
    /// from `c`; false: the point mirror. Results: A + D is a pentagon,
    /// A - D a right triangle at `c`, Simplify(A) = A.
    fn corner(&mut self, c: (i128, i128), max: bool, l: i64) {
        let l = l as i128;
        let k = if max { 1 } else { -1 };
        let at = |dx: i128, dy: i128| {
            let x = i64::try_from(c.0 + k * dx * l).expect("corner fits i64");
            let y = i64::try_from(c.1 + k * dy * l).expect("corner fits i64");
            pt(x, y)
        };
        let path = |v: &[(i128, i128)]| -> C { v.iter().map(|&(dx, dy)| at(dx, dy)).collect() };
        let a = path(&[(-1, -1), (0, -1), (0, 0), (-1, 0)]);
        self.subject.push(a.clone());
        self.clip
            .push(path(&[(-2, -1), (-1, -2), (0, -1), (-1, 0)]));
        self.union
            .push(vec![path(&[(-2, -1), (-1, -2), (0, -1), (0, 0), (-1, 0)])]);
        self.difference
            .push(vec![path(&[(0, -1), (0, 0), (-1, 0)])]);
        self.simplify.push(vec![a]);
    }

    /// Bar [x0, x1] x [-L/2, L/2] (subject) and a diamond of radius L at the
    /// origin (clip); x0 < -L and x1 > L.
    fn span_bar(&mut self, x0: i64, x1: i64, l: i64) {
        let h = l / 2;
        let bar = rect(x0, -h, x1, h);
        self.subject.push(bar.clone());
        self.clip.push(poly(&[(0, -l), (l, 0), (0, l), (-l, 0)]));
        self.union.push(vec![poly(&[
            (x0, -h),
            (-h, -h),
            (0, -l),
            (h, -h),
            (x1, -h),
            (x1, h),
            (h, h),
            (0, l),
            (-h, h),
            (x0, h),
        ])]);
        self.difference
            .push(vec![poly(&[(x0, -h), (-h, -h), (-l, 0), (-h, h), (x0, h)])]);
        self.difference
            .push(vec![poly(&[(h, -h), (x1, -h), (x1, h), (h, h), (l, 0)])]);
        self.simplify.push(vec![bar]);
    }

    fn finish(self, probe: Probe, e: u32, note: &'static str) -> ProbeInput {
        ProbeInput {
            probe,
            subject: self.subject,
            clip: self.clip,
            expected: Some(Expected {
                union: self.union,
                difference: self.difference,
                simplify: self.simplify,
            }),
            expected_area2: None,
            min_feature: None,
            bound_exp: e,
            size: 0,
            note,
        }
    }
}

/// Range probe at bound exponent `e` (BoundMax / BoundMin move with `e`; the
/// out-of-range probes do not). Panics for non-range probes.
pub fn build_range(p: Probe, e: u32) -> ProbeInput {
    let (hi, lo) = (bound_max(e) as i128, bound_min(e) as i128);
    let mut parts = Parts::new();
    let note = match p {
        Probe::BoundMax => {
            parts.corner((hi, hi), true, CORNER_L);
            parts.corner((-hi, -hi), false, CORNER_L);
            "corners at (B, B) and (-B, -B), B = bound_max(e)"
        }
        Probe::BoundMin => {
            parts.corner((lo, lo), false, CORNER_L);
            parts.corner((hi, hi), true, CORNER_L);
            "corners at (-2^e, -2^e) and (bound_max(e), bound_max(e)): coordinate span 2^63 - 1 at e = 62"
        }
        Probe::JustOutside => {
            let (hi, lo) = (
                bound_max(LEGAL_EXP) as i128 + 1,
                bound_min(LEGAL_EXP) as i128 - 1,
            );
            parts.corner((hi, hi), true, CORNER_L);
            parts.corner((lo, lo), false, CORNER_L);
            "corners at (2^62, 2^62) and (-2^62 - 1, -2^62 - 1)"
        }
        Probe::IMax => {
            parts.corner((i64::MAX as i128, i64::MAX as i128), true, CORNER_L);
            "corner at (i64::MAX, i64::MAX)"
        }
        Probe::IMin => {
            parts.corner((i64::MIN as i128, i64::MIN as i128), false, CORNER_L);
            "corner at (i64::MIN, i64::MIN)"
        }
        Probe::Span2N1 => {
            parts.span_bar(-(1i64 << 62), 1i64 << 62, CORNER_L);
            "bar from x = -2^62 to x = 2^62 (span 2^63) crossed by a diamond"
        }
        other => panic!("{} is not a range probe", other.name()),
    };
    let e = match p {
        Probe::BoundMax | Probe::BoundMin => e,
        _ => LEGAL_EXP,
    };
    parts.finish(p, e, note)
}

/// The range templates at small coordinates (corners at (3L, 3L) and
/// (-3L, -3L), bar from -3L to 3L), labelled BoundMax / BoundMin / Span2N1:
/// lets a test check the expected shapes against the engine where the
/// arithmetic cannot overflow.
pub fn small_templates(l: i64) -> Vec<ProbeInput> {
    let c = 3 * l as i128;
    let mut max = Parts::new();
    max.corner((c, c), true, l);
    let mut min = Parts::new();
    min.corner((-c, -c), false, l);
    let mut bar = Parts::new();
    bar.span_bar(-3 * l, 3 * l, l);
    vec![
        max.finish(Probe::BoundMax, LEGAL_EXP, "small max corner"),
        min.finish(Probe::BoundMin, LEGAL_EXP, "small min corner"),
        bar.finish(Probe::Span2N1, LEGAL_EXP, "small bar"),
    ]
}

// ------------------------------------------------------- degenerate probes

/// Octagon (r, h) counter-clockwise from angle -22.5 degrees.
fn octagon(r: i64, h: i64) -> Vec<(i64, i64)> {
    vec![
        (r, -h),
        (r, h),
        (h, r),
        (-h, r),
        (-r, h),
        (-r, -h),
        (-h, -r),
        (h, -r),
    ]
}

/// Minkowski capsule of segment a -> b and polygon `v`, built the generic
/// way (the arc at b from the lowest to the highest vertex along the normal,
/// then the arc at a back). For a == b the normal is taken from (1, 0), so the
/// two arc ends repeat a vertex.
fn capsule(v: &[(i64, i64)], a: (i64, i64), b: (i64, i64)) -> C {
    let (dx, dy) = if a == b {
        (1, 0)
    } else {
        (b.0 - a.0, b.1 - a.1)
    };
    let (nx, ny) = (-dy as i128, dx as i128);
    let dot = |q: (i64, i64)| q.0 as i128 * nx + q.1 as i128 * ny;
    let (mut i_min, mut i_max) = (0, 0);
    for i in 1..v.len() {
        if dot(v[i]) < dot(v[i_min]) {
            i_min = i;
        }
        if dot(v[i]) > dot(v[i_max]) {
            i_max = i;
        }
    }
    let n = v.len();
    let mut out = Vec::with_capacity(n + 2);
    let mut i = i_min;
    loop {
        out.push(pt(b.0 + v[i].0, b.1 + v[i].1));
        if i == i_max {
            break;
        }
        i = (i + 1) % n;
    }
    let mut i = i_max;
    loop {
        out.push(pt(a.0 + v[i].0, a.1 + v[i].1));
        if i == i_min {
            break;
        }
        i = (i + 1) % n;
    }
    out
}

fn reversed(c: &C) -> C {
    c.iter().rev().copied().collect()
}

/// Every vertex repeated `k` times, plus the first vertex once more at the end.
fn repeated(c: &C, k: usize) -> C {
    let mut out: C = c.iter().flat_map(|p| std::iter::repeat_n(*p, k)).collect();
    out.push(c[0]);
    out
}

/// Probe in local nm coordinates; `finish` moves it to the S-A origin offset
/// and multiplies by SCALE_S.
struct Local {
    subject: Vec<C>,
    clip: Vec<C>,
    area2: Option<[i128; 3]>,
    min_feature: Option<i64>,
    note: &'static str,
}

impl Local {
    fn finish(self, probe: Probe, s: i64, size: usize) -> ProbeInput {
        let (ox, oy) = (ORIGIN_OFFSET_NM, -ORIGIN_OFFSET_NM);
        let map = |c: &C| -> C {
            c.iter()
                .map(|p| {
                    let x = (p.x + ox)
                        .checked_mul(s)
                        .expect("probe x * SCALE_S fits i64");
                    let y = (p.y + oy)
                        .checked_mul(s)
                        .expect("probe y * SCALE_S fits i64");
                    pt(x, y)
                })
                .collect()
        };
        let s2 = s as i128 * s as i128;
        ProbeInput {
            probe,
            subject: self.subject.iter().map(map).collect(),
            clip: self.clip.iter().map(map).collect(),
            expected: None,
            expected_area2: self.area2.map(|a| a.map(|v| v * s2)),
            min_feature: self.min_feature.map(|m| m * s),
            bound_exp: LEGAL_EXP,
            size,
            note: self.note,
        }
    }
}

fn sq(n: i64) -> i128 {
    2 * (n as i128) * (W as i128) * (W as i128)
}

/// R = [0, 4W] x [0, 2W] and R2 = [3W, 6W] x [W, 3W]: |R u R2| = 13 W^2,
/// |R - R2| = 7 W^2, |R| = 8 W^2 (doubled below).
fn r_r2() -> (C, C, [i128; 3]) {
    (
        rect(0, 0, 4 * W, 2 * W),
        rect(3 * W, W, 6 * W, 3 * W),
        [sq(13), sq(7), sq(8)],
    )
}

fn degenerate(p: Probe) -> Local {
    let oct = octagon(OCT_R, OCT_H);
    let local = |subject, clip, area2, min_feature, note| Local {
        subject,
        clip,
        area2,
        min_feature,
        note,
    };
    match p {
        Probe::ZeroLengthD01 => {
            let zl = capsule(&oct, (0, 0), (0, 0));
            let tr = capsule(&oct, (0, 0), (3 * W, 0));
            let cut = rect(W, -2 * OCT_R, 2 * W, 2 * OCT_R);
            let track = area2(&tr);
            let band = 2 * (W as i128) * (2 * OCT_R as i128);
            local(
                vec![zl, tr],
                vec![cut],
                Some([track + band, track - band, track]),
                None,
                "zero-length D01 through the generic capsule formula (octagon with repeated vertices) at the start of a track",
            )
        }
        Probe::ZeroWidthCapsule => {
            let zero = octagon(0, 0);
            let one = octagon(1, 0);
            let c0 = capsule(&zero, (0, 0), (4 * W, 0));
            let c1 = capsule(&one, (0, 2 * W), (4 * W, 2 * W));
            let c2 = capsule(&one, (0, 4 * W), (4 * W, 8 * W));
            let cut = rect(W, -W, 2 * W, 9 * W);
            let caps = area2(&c0) + area2(&c1) + area2(&c2);
            // each 2 nm capsule loses a W x 2 band to the cut
            let lost = 2 * 2 * (2 * W as i128);
            let cut_area = 2 * (W as i128) * (10 * W as i128);
            local(
                vec![c0, c1, c2],
                vec![cut],
                Some([caps + cut_area - lost, caps - lost, caps]),
                Some(1),
                "C,0 capsule (r = 0) and 2 nm wide capsules (r = 1, horizontal and 45 degrees)",
            )
        }
        Probe::RegionLt3Points => {
            let (r, r2, a) = r_r2();
            local(
                vec![
                    r,
                    poly(&[(W, W)]),
                    poly(&[(W, W), (2 * W, W)]),
                    poly(&[(8 * W, 8 * W), (9 * W, 8 * W), (9 * W, 8 * W)]),
                ],
                vec![
                    poly(&[(5 * W, 2 * W)]),
                    poly(&[(4 * W, 2 * W), (5 * W, 2 * W)]),
                    r2,
                ],
                Some(a),
                None,
                "regions with 1, 2 and 3 (one repeated) points next to ordinary rectangles",
            )
        }
        Probe::ZeroAreaRegion => {
            let (r, r2, a) = r_r2();
            local(
                vec![
                    r,
                    poly(&[(-W, W), (2 * W, W), (5 * W, W)]),
                    poly(&[(W, 2 * W), (3 * W, 2 * W), (3 * W, 2 * W), (W, 2 * W)]),
                    poly(&[(8 * W, 0), (9 * W, W), (8 * W, 0)]),
                ],
                vec![r2, poly(&[(4 * W, 2 * W), (5 * W, 2 * W), (6 * W, 2 * W)])],
                Some(a),
                None,
                "zero-area regions: collinear points across a rectangle, a flat rectangle on its edge, an out-and-back spike",
            )
        }
        Probe::Bowtie => local(
            vec![
                poly(&[(0, 0), (2 * W, 2 * W), (2 * W, 0), (0, 2 * W)]),
                poly(&[
                    (4 * W, 0),
                    (5 * W, 0),
                    (5 * W, W),
                    (6 * W, W),
                    (6 * W, 2 * W),
                    (5 * W, 2 * W),
                    (5 * W, W),
                    (4 * W, W),
                ]),
            ],
            vec![rect(0, 0, 2 * W, W)],
            Some([sq(5), sq(3), sq(4)]),
            None,
            "bowtie crossing itself at an integer point and a figure-8 touching itself at a vertex",
        ),
        Probe::DuplicatePoints => {
            let (r, r2, a) = r_r2();
            local(
                vec![repeated(&r, 3)],
                vec![repeated(&r2, 2)],
                Some(a),
                None,
                "every vertex repeated (x3 subject, x2 clip) plus a repeated closing point",
            )
        }
        Probe::CoincidentCutIn => {
            let w = W;
            let key = poly(&[
                (0, 0),
                (4 * w, 0),
                (4 * w, 4 * w),
                (2 * w, 4 * w),
                (2 * w, 3 * w),
                (3 * w, 3 * w),
                (3 * w, w),
                (w, w),
                (w, 3 * w),
                (2 * w, 3 * w),
                (2 * w, 4 * w),
                (0, 4 * w),
            ]);
            local(
                vec![key, rect(5 * W, 0, 7 * W, 2 * W), rect(7 * W, 0, 9 * W, 2 * W)],
                vec![rect(6 * W, W, 8 * W, 3 * W)],
                Some([sq(22), sq(18), sq(20)]),
                None,
                "region with a hole joined by a zero-width cut-in (coincident opposite edges) and two regions sharing an edge",
            )
        }
        Probe::LpcDuplicateContour => {
            let r = rect(0, 0, 4 * W, 2 * W);
            let r3 = rect(8 * W, 0, 10 * W, 2 * W);
            local(
                vec![r.clone(), r.clone(), r3.clone(), reversed(&r3)],
                vec![r],
                Some([sq(8), 0, sq(8)]),
                None,
                "the same contour twice dark and once clear (LPC), and a contour with its reverse (NonZero winding 0)",
            )
        }
        Probe::SubMicronGap => {
            let mut subject = Vec::new();
            let mut x = 0;
            for g in [2, 4, 100, 998, 0] {
                subject.push(rect(x, 0, x + 2 * W, 2 * W));
                x += 2 * W + g;
            }
            let third = subject[2].clone();
            let d = |cx: i64| poly(&[(cx, 5 * W), (cx + W, 6 * W), (cx, 7 * W), (cx - W, 6 * W)]);
            subject.push(d(0));
            subject.push(d(2 * W + 2));
            subject.push(rect(0, 8 * W, 2 * W, 10 * W));
            subject.push(rect(0, 10 * W + 2, 2 * W, 12 * W + 2));
            local(
                subject,
                vec![third],
                Some([sq(32), sq(28), sq(32)]),
                Some(2),
                "squares 2, 4, 100 and 998 nm apart, diamonds with tips 2 nm apart, a 2 nm horizontal gap",
            )
        }
        Probe::Empty => local(Vec::new(), Vec::new(), Some([0, 0, 0]), None, "no contours"),
        other => panic!("{} is not a degenerate probe", other.name()),
    }
}

// --------------------------------------------------------- ABSOLUTE probes

/// Half length of the adversarial strips (nm before SCALE_S).
const ABS_X: i64 = 10_000;

fn absolute(p: Probe, size: usize) -> Local {
    let n = size as i64;
    let local = |subject, clip, min_feature, note| Local {
        subject,
        clip,
        area2: None,
        min_feature: Some(min_feature),
        note,
    };
    match p {
        Probe::AbsNearConcurrentBundle => {
            // strips 3 units thick whose centre lines pass within 0.5 of the origin
            let strip = |s: i64, d: i64| -> C {
                let (a, b) = ((-ABS_X, -s), (ABS_X, s + d));
                poly(&[a, b, (b.0, b.1 + 3), (a.0, a.1 + 3)])
            };
            let subject = (0..n)
                .map(|i| strip(-ABS_X + 2 * ABS_X * i / n + i % 3, i % 2))
                .collect();
            local(
                subject,
                vec![strip(ABS_X / 3 + 1, 1), strip(-ABS_X / 5 - 1, 0)],
                2,
                "near-concurrent bundle: thin strips with distinct slopes through (almost) one point",
            )
        }
        Probe::AbsHalfIntegerGrid45 => {
            // x - y = odd and x + y = even: every crossing is at a half-integer
            let t = 50;
            let x = (n + 2) * 2 * t;
            let a = |c: i64| -> C {
                poly(&[(-x, -x - c - 2), (x, x - c - 2), (x, x - c), (-x, -x - c)])
            };
            let b =
                |d: i64| -> C { poly(&[(-x, d + x), (x, d - x), (x, d + 2 - x), (-x, d + 2 + x)]) };
            let mut subject: Vec<C> = (0..n).map(|k| a(2 * k * t + 1 - n * t)).collect();
            subject.extend((0..n).map(|m| b(2 * m * t - n * t)));
            let clip = (0..n)
                .step_by(2)
                .map(|k| a(2 * k * t + 2 - n * t))
                .collect();
            local(
                subject,
                clip,
                1,
                "45-degree grid of strips 2 apart on x - y = odd and x + y = even (half-integer crossings)",
            )
        }
        Probe::AbsThinStrip => {
            // strips 1-3 units thick along (7, 3) crossed by strips along (-2, 5)
            let t = 40;
            let k = ABS_X / 7;
            let u = |i: i64| -> C {
                let (bx, by, w) = (0, i * t - n * t / 2, 1 + i % 3);
                let (a, b) = ((bx - 7 * k, by - 3 * k), (bx + 7 * k, by + 3 * k));
                poly(&[a, b, (b.0, b.1 + w), (a.0, a.1 + w)])
            };
            let v = |j: i64| -> C {
                let (bx, by, w) = (j * t - n * t / 2, 0, 1 + j % 3);
                let (a, b) = ((bx + 2 * k, by - 5 * k), (bx - 2 * k, by + 5 * k));
                poly(&[a, (a.0 + w, a.1), (b.0 + w, b.1), b])
            };
            let mut subject: Vec<C> = (0..n).map(u).collect();
            subject.push(v(n));
            local(
                subject,
                (0..n).map(v).collect(),
                1,
                "strips 1-3 units thick along (7, 3) crossed by strips along (-2, 5)",
            )
        }
        other => panic!("{} is not an ABSOLUTE probe", other.name()),
    }
}

/// Probe `p` with coordinates x `scale_s` (range probes: engine units at the
/// documented bound; ABSOLUTE probes: default size).
pub fn build(p: Probe, scale_s: i64) -> ProbeInput {
    match p.family() {
        ProbeFamily::Range => build_range(p, LEGAL_EXP),
        ProbeFamily::Degenerate => degenerate(p).finish(p, scale_s, 0),
        ProbeFamily::Absolute => build_sized(p, scale_s, p.default_size()),
    }
}

/// ABSOLUTE probe of a given size (sweep).
pub fn build_sized(p: Probe, scale_s: i64, size: usize) -> ProbeInput {
    absolute(p, size).finish(p, scale_s, size)
}

/// Doubled area of a set of shapes (shoelace per contour, i128).
pub fn shapes_area2(s: &IntShapes<i64>) -> i128 {
    s.iter().flatten().map(|c| area2(c)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bound_max_probe_reaches_exactly_2_pow_62_minus_1() {
        let p = build(Probe::BoundMax, 1);
        assert_eq!(p.coord_range(), Some((-((1 << 62) - 1), (1 << 62) - 1)));
        assert_eq!(bound_max(LEGAL_EXP), (1i64 << 62) - 1);
        assert!(p.in_bound(LEGAL_EXP));
        let m = build(Probe::BoundMin, 1);
        assert_eq!(m.coord_range(), Some((-(1 << 62), (1 << 62) - 1)));
        assert!(m.in_bound(LEGAL_EXP));
        for q in [Probe::JustOutside, Probe::IMin, Probe::IMax, Probe::Span2N1] {
            assert!(!build(q, 1).in_bound(LEGAL_EXP), "{}", q.name());
        }
        assert_eq!(build(Probe::IMax, 1).coord_range().unwrap().1, i64::MAX);
        assert_eq!(build(Probe::IMin, 1).coord_range().unwrap().0, i64::MIN);
        let s = build(Probe::Span2N1, 1).coord_range().unwrap();
        assert_eq!(s.1 as i128 - s.0 as i128, 1i128 << 63);
        let t = build_range(Probe::BoundMax, 61);
        assert_eq!(t.coord_range(), Some((-(1 << 61), 1 << 61)));
        assert!(t.in_bound(61) && !t.in_bound(60));
    }

    #[test]
    fn expected_results_are_counter_clockwise_and_add_up() {
        let l2 = (CORNER_L as i128).pow(2);
        for p in Probe::ALL
            .into_iter()
            .filter(|p| p.family() == ProbeFamily::Range)
        {
            let q = build(p, 1);
            let e = q.expected.as_ref().unwrap();
            for s in [&e.union, &e.difference, &e.simplify] {
                for c in s.iter().flatten() {
                    assert!(area2(c) > 0, "{} not counter-clockwise", p.name());
                }
            }
            if p != Probe::Span2N1 {
                // per corner: |A + D| = 2.5 L^2, |A - D| = L^2 / 2, |A| = L^2
                let corners = q.subject.len() as i128;
                assert_eq!(shapes_area2(&e.union), corners * 5 * l2, "{}", p.name());
                assert_eq!(shapes_area2(&e.difference), corners * l2, "{}", p.name());
                assert_eq!(shapes_area2(&e.simplify), corners * 2 * l2, "{}", p.name());
            }
        }
        // bar (h = L/2): the diamond sticks out by two tips of area h^2 each,
        // and |bar n D| = |D| - 2 h^2 = 8 h^2 - 2 h^2 = 6 h^2 (doubled areas below)
        let q = build(Probe::Span2N1, 1);
        let e = q.expected.unwrap();
        let (bar, h) = (area2(&q.subject[0]), (CORNER_L / 2) as i128);
        assert_eq!(shapes_area2(&e.union), bar + 2 * 2 * h * h);
        assert_eq!(shapes_area2(&e.difference), bar - 2 * 6 * h * h);
    }

    #[test]
    fn degenerate_areas_match_the_shoelace_of_simple_parts() {
        // Probes whose subject parts are simple, disjoint and counter-clockwise:
        // Simplify(subject) area = sum of the part areas.
        for p in [Probe::SubMicronGap, Probe::CoincidentCutIn] {
            let q = build(p, 1);
            let sum: i128 = q.subject.iter().map(|c| area2(c)).sum();
            assert_eq!(sum, q.expected_area2.unwrap()[2], "{}", p.name());
        }
        let z = build(Probe::ZeroWidthCapsule, 1);
        assert_eq!(area2(&z.subject[0]), 0, "C,0 capsule has no area");
        assert_eq!(build(Probe::Empty, 1).coord_range(), None);
        let s = build(Probe::ZeroLengthD01, 1);
        let octagon_area2 = 2 * (4 * (OCT_R as i128).pow(2) - 2 * ((OCT_R - OCT_H) as i128).pow(2));
        assert_eq!(area2(&s.subject[0]), octagon_area2);
        assert_eq!(s.subject[0].len(), 10, "octagon with two repeated vertices");
    }

    #[test]
    fn scale_and_offset_are_applied() {
        let a = build(Probe::Bowtie, 1);
        let b = build(Probe::Bowtie, 4);
        assert_eq!(b.subject[0][0].x, a.subject[0][0].x * 4);
        assert_eq!(
            b.expected_area2.unwrap()[0],
            a.expected_area2.unwrap()[0] * 16
        );
        assert_eq!(a.subject[0][0], pt(ORIGIN_OFFSET_NM, -ORIGIN_OFFSET_NM));
        for p in Probe::ALL {
            let q = build(p, 1);
            assert_eq!(q.probe, p);
            if p.family() == ProbeFamily::Absolute {
                for &n in p.sweep_sizes() {
                    assert!(!build_sized(p, 1, n).subject.is_empty());
                }
            }
        }
    }
}
