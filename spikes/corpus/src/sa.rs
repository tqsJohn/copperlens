//! S-A corpus: seven program-generated single-layer families (D8) sized by
//! E6 boolean input edges (PC-008), plus the painted-pour stroke corpus that is
//! used only by the E6 vs stroke comparison (rule 3).
//!
//! Layouts are written in board-local nanometres with one board-level origin.
//! [`Sink`] then shifts the whole board by `origin_offset_nm` (x + offset,
//! y - offset, so +-0.3 m puts both signs in play) and multiplies everything by
//! the resolution factor (`Resolution::Nm0_1` = coordinates x 10, the 0.1 nm
//! i64 control group). Edge counts come from an [`EdgeModel`] supplied by the
//! harness, because "input edges" are counted after E6 polygonization, which
//! depends on epsilon.

use crate::prng::SplitMix64;
use i_overlay::i_float::int::point::IntPoint;

pub type Pt = IntPoint<i64>;

pub const MM: i64 = 1_000_000;
pub const UM: i64 = 1_000;
/// Board-level origin offset (0.3 m): x + offset, y - offset.
pub const ORIGIN_OFFSET_NM: i64 = 300_000_000;
/// Family `i` uses seed `SEED_BASE + i`.
pub const SEED_BASE: u64 = 0x5A00_0000;
/// Seed of the painted-pour stroke corpus (next index after the seven families).
pub const STROKES_SEED: u64 = SEED_BASE + 7;
/// Allowed deviation of the E6 input edge count from the target (PC-008).
pub const EDGE_TOLERANCE_PERCENT: usize = 5;

/// One layer primitive, before E6 polygonization.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Primitive {
    /// D01 draw with a circular aperture of radius `r` (E6 capsule).
    Track { a: Pt, b: Pt, r: i64 },
    /// Circular flash.
    Circle { c: Pt, r: i64 },
    /// Ring flash (circle aperture with a round hole).
    Annulus { c: Pt, r_out: i64, r_in: i64 },
    /// G36/G37 region with straight edges, counter-clockwise.
    Region { pts: Vec<Pt> },
}

/// One layer: dark primitives are united, then clear primitives are subtracted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LayerCorpus {
    pub positive: Vec<Primitive>,
    pub clear: Vec<Primitive>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Resolution {
    Nm1,
    Nm0_1,
}

impl Resolution {
    pub fn units_per_nm(self) -> i64 {
        match self {
            Resolution::Nm1 => 1,
            Resolution::Nm0_1 => 10,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Resolution::Nm1 => "nm1",
            Resolution::Nm0_1 => "nm0_1",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    CapsuleGridT,
    PourMinusClearance,
    PadFlashUnion,
    PlaneAntipads,
    PanelSr4x6,
    PaintedPour,
    FlexStrip1200mm,
}

impl Family {
    pub const ALL: [Family; 7] = [
        Family::CapsuleGridT,
        Family::PourMinusClearance,
        Family::PadFlashUnion,
        Family::PlaneAntipads,
        Family::PanelSr4x6,
        Family::PaintedPour,
        Family::FlexStrip1200mm,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Family::CapsuleGridT => "CapsuleGridT",
            Family::PourMinusClearance => "PourMinusClearance",
            Family::PadFlashUnion => "PadFlashUnion",
            Family::PlaneAntipads => "PlaneAntipads",
            Family::PanelSr4x6 => "PanelSr4x6",
            Family::PaintedPour => "PaintedPour",
            Family::FlexStrip1200mm => "FlexStrip1200mm",
        }
    }

    pub fn index(self) -> u64 {
        Self::ALL.iter().position(|f| *f == self).unwrap_or(0) as u64
    }

    /// `0x5A00_0000 + i` for family index `i`.
    pub fn seed(self) -> u64 {
        SEED_BASE + self.index()
    }

    pub fn from_name(name: &str) -> Option<Family> {
        Self::ALL.into_iter().find(|f| f.name() == name)
    }
}

/// E6 boolean input edges of one primitive (already in final units).
pub trait EdgeModel {
    fn edges(&self, p: &Primitive) -> usize;
}

/// Counts every primitive as zero edges; used where only the geometry matters.
pub struct NoEdges;

impl EdgeModel for NoEdges {
    fn edges(&self, _p: &Primitive) -> usize {
        0
    }
}

/// Generates family `f` with `target_edges` E6 boolean input edges (+-5 %).
pub fn generate(
    f: Family,
    target_edges: usize,
    origin_offset_nm: i64,
    resolution: Resolution,
    seed: u64,
    model: &dyn EdgeModel,
) -> LayerCorpus {
    let mut sink = Sink::new(model, resolution, origin_offset_nm);
    match f {
        Family::CapsuleGridT => capsule_grid_t(&mut sink, target_edges, seed),
        Family::PourMinusClearance => pour_minus_clearance(&mut sink, target_edges, seed),
        Family::PadFlashUnion => pad_flash_union(&mut sink, target_edges, seed),
        Family::PlaneAntipads => plane_antipads(&mut sink, target_edges, seed),
        Family::PanelSr4x6 => panel_sr4x6(&mut sink, target_edges, seed),
        Family::PaintedPour => painted(&mut sink, Stop::Edges(target_edges), seed),
        Family::FlexStrip1200mm => flex_strip(&mut sink, target_edges, seed),
    }
    sink.corpus
}

/// `n_strokes` short D01 strokes of a painted pour (rule 3 comparison corpus),
/// at 1 nm resolution with the standard origin offset. Consecutive strokes of
/// one hatch run share end points (one continuous D01 sequence).
pub fn painted_pour_strokes(n_strokes: usize, seed: u64) -> Vec<Primitive> {
    let mut sink = Sink::new(&NoEdges, Resolution::Nm1, ORIGIN_OFFSET_NM);
    painted(&mut sink, Stop::Strokes(n_strokes), seed);
    sink.corpus.positive
}

/// Groups consecutive tracks that continue each other (same radius, shared
/// end point) into polylines: one stroke path per D01 run.
pub fn track_polylines(prims: &[Primitive]) -> Vec<(Vec<Pt>, i64)> {
    let mut out: Vec<(Vec<Pt>, i64)> = Vec::new();
    for p in prims {
        if let Primitive::Track { a, b, r } = p {
            if let Some((path, pr)) = out.last_mut() {
                if *pr == *r && path.last() == Some(a) {
                    path.push(*b);
                    continue;
                }
            }
            out.push((vec![*a, *b], *r));
        }
    }
    out
}

// ---------------------------------------------------------------- building

struct Sink<'a> {
    model: &'a dyn EdgeModel,
    res: i64,
    off: i64,
    corpus: LayerCorpus,
    edges: usize,
}

impl<'a> Sink<'a> {
    fn new(model: &'a dyn EdgeModel, resolution: Resolution, off: i64) -> Self {
        Self {
            model,
            res: resolution.units_per_nm(),
            off,
            corpus: LayerCorpus::default(),
            edges: 0,
        }
    }

    fn pt(&self, p: Pt) -> Pt {
        IntPoint::new((p.x + self.off) * self.res, (p.y - self.off) * self.res)
    }

    fn map(&self, p: &Primitive) -> Primitive {
        match p {
            Primitive::Track { a, b, r } => Primitive::Track {
                a: self.pt(*a),
                b: self.pt(*b),
                r: r * self.res,
            },
            Primitive::Circle { c, r } => Primitive::Circle {
                c: self.pt(*c),
                r: r * self.res,
            },
            Primitive::Annulus { c, r_out, r_in } => Primitive::Annulus {
                c: self.pt(*c),
                r_out: r_out * self.res,
                r_in: r_in * self.res,
            },
            Primitive::Region { pts } => Primitive::Region {
                pts: pts.iter().map(|p| self.pt(*p)).collect(),
            },
        }
    }

    fn edges_of(&self, p: &Primitive) -> usize {
        self.model.edges(&self.map(p))
    }

    fn add(&mut self, positive: bool, p: Primitive) {
        let p = self.map(&p);
        self.edges += self.model.edges(&p);
        if positive {
            self.corpus.positive.push(p);
        } else {
            self.corpus.clear.push(p);
        }
    }

    /// Adds items until `target` edges; an item that would overshoot the
    /// upper tolerance ends the loop, then `filler` tops up to the lower one.
    fn drive(
        &mut self,
        target: usize,
        seed: u64,
        mut item: impl FnMut(usize, &mut SplitMix64) -> Vec<(bool, Primitive)>,
        mut filler: impl FnMut(usize) -> (bool, Primitive),
    ) {
        let (lo, hi) = window(target);
        let mut rng = SplitMix64::new(seed);
        let mut t = 0;
        while self.edges < target {
            let prims = item(t, &mut rng);
            let e: usize = prims.iter().map(|(_, p)| self.edges_of(p)).sum();
            if self.edges + e > hi {
                break;
            }
            for (positive, p) in prims {
                self.add(positive, p);
            }
            t += 1;
        }
        let mut k = 0;
        while self.edges < lo {
            let (positive, p) = filler(k);
            self.add(positive, p);
            k += 1;
        }
    }

    /// Average edges of the first items, for sizing the grid.
    fn estimate_items(
        &self,
        target: usize,
        seed: u64,
        mut item: impl FnMut(usize, &mut SplitMix64) -> Vec<(bool, Primitive)>,
    ) -> usize {
        const PROBE: usize = 64;
        let mut rng = SplitMix64::new(seed ^ 0x0BAD_5EED);
        let mut edges = 0;
        for t in 0..PROBE {
            edges += item(t, &mut rng)
                .iter()
                .map(|(_, p)| self.edges_of(p))
                .sum::<usize>();
        }
        let avg = (edges / PROBE).max(1);
        (target / avg).max(1)
    }
}

fn window(target: usize) -> (usize, usize) {
    let d = target * EDGE_TOLERANCE_PERCENT / 100;
    (target - d, target + d)
}

fn pt(x: i64, y: i64) -> Pt {
    IntPoint::new(x, y)
}

fn track(ax: i64, ay: i64, bx: i64, by: i64, r: i64) -> Primitive {
    Primitive::Track {
        a: pt(ax, ay),
        b: pt(bx, by),
        r,
    }
}

fn circle(x: i64, y: i64, r: i64) -> Primitive {
    Primitive::Circle { c: pt(x, y), r }
}

fn annulus(x: i64, y: i64, r_out: i64, r_in: i64) -> Primitive {
    Primitive::Annulus {
        c: pt(x, y),
        r_out,
        r_in,
    }
}

fn region(pts: &[(i64, i64)]) -> Primitive {
    Primitive::Region {
        pts: pts.iter().map(|&(x, y)| pt(x, y)).collect(),
    }
}

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Primitive {
    region(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
}

/// Deterministic per-key value, independent of the item stream.
fn mix(seed: u64, key: u64) -> u64 {
    SplitMix64::new(seed ^ key.wrapping_mul(0x9E37_79B9_7F4A_7C15)).next_u64()
}

/// Grid width for `n` items laid out roughly square.
fn grid_cols(n: usize) -> usize {
    n.isqrt().max(2)
}

/// Unit-ish integer directions: 8 compass points, diagonals scaled by 0.7071.
fn dir8(i: usize, len: i64) -> (i64, i64) {
    let d = len * 7_071 / 10_000;
    [
        (len, 0),
        (d, d),
        (0, len),
        (-d, d),
        (-len, 0),
        (-d, -d),
        (0, -len),
        (d, -d),
    ][i % 8]
}

// ---------------------------------------------------------------- families

/// Track grid: rows of consecutive capsules, vertical stubs ending on the next
/// row's centre line (T junctions), some 45-degree jogs to via pads.
fn capsule_grid_t(sink: &mut Sink, target: usize, seed: u64) {
    const PX: i64 = 2 * MM;
    const PY: i64 = 1_600 * UM;
    let item = |cols: usize| {
        move |t: usize, rng: &mut SplitMix64| {
            let (i, j) = ((t % cols) as i64, (t / cols) as i64);
            let r_row = [50 * UM, 75 * UM, 100 * UM][(mix(seed, j as u64) % 3) as usize];
            let (x0, y0) = (i * PX, j * PY);
            let mut v = vec![(true, track(x0, y0, x0 + PX, y0, r_row))];
            let xs = x0 + PX / 2 + rng.range_i64(-300 * UM, 300 * UM);
            let r_stub = if rng.chance(50) { 50 * UM } else { 75 * UM };
            v.push((true, track(xs, y0, xs, y0 + PY, r_stub)));
            if rng.chance(40) {
                let (ym, d) = (y0 + PY / 2, 400 * UM);
                v.push((true, track(xs, ym, xs + d, ym + d, 50 * UM)));
                v.push((true, circle(xs + d, ym + d, 200 * UM)));
            }
            v
        }
    };
    let n = sink.estimate_items(target, seed, item(32));
    let cols = grid_cols(n);
    sink.drive(target, seed, item(cols), |k| {
        (true, circle(k as i64 * 500 * UM, -2 * MM, 100 * UM))
    });
}

/// One large pour region minus via / pad / track clearances (some overlap).
fn pour_minus_clearance(sink: &mut Sink, target: usize, seed: u64) {
    const G: i64 = 2_500 * UM;
    let item = |cols: usize| {
        move |t: usize, rng: &mut SplitMix64| {
            let (i, j) = ((t % cols) as i64, (t / cols) as i64);
            let cx = G * (i + 1) + rng.range_i64(-500 * UM, 500 * UM);
            let cy = G * (j + 1) + rng.range_i64(-500 * UM, 500 * UM);
            match rng.range_i64(0, 99) {
                0..=49 => vec![(false, circle(cx, cy, 350 * UM))],
                50..=64 => vec![
                    (false, circle(cx, cy, 350 * UM)),
                    (false, circle(cx + 600 * UM, cy, 350 * UM)),
                ],
                65..=84 => {
                    let (hx, hy) = dir8(rng.index(3), 500 * UM);
                    vec![(false, track(cx - hx, cy - hy, cx + hx, cy + hy, 400 * UM))]
                }
                _ => {
                    let len = rng.range_i64(2 * MM, 4 * MM);
                    let (dx, dy) = dir8(rng.index(8), len);
                    vec![(false, track(cx, cy, cx + dx, cy + dy, 250 * UM))]
                }
            }
        }
    };
    let n = sink.estimate_items(target, seed, item(32));
    let cols = grid_cols(n);
    let rows = n.div_ceil(cols) as i64;
    let (w, h, c) = ((cols as i64 + 1) * G, (rows + 1) * G, 2 * MM);
    sink.add(
        true,
        region(&[
            (c, 0),
            (w - c, 0),
            (w, c),
            (w, h - c),
            (w - c, h),
            (c, h),
            (0, h - c),
            (0, c),
        ]),
    );
    sink.drive(target, seed, item(cols), |k| {
        (false, circle(G + k as i64 * G, G / 2, 350 * UM))
    });
}

/// Many overlapping pad flashes: BGA groups, stitching rows, obround SMD pads
/// with via-in-pad, annular via pads.
fn pad_flash_union(sink: &mut Sink, target: usize, seed: u64) {
    const G: i64 = 3 * MM;
    let item = |cols: usize| {
        move |t: usize, rng: &mut SplitMix64| {
            let (i, j) = ((t % cols) as i64, (t / cols) as i64);
            let x = G * i + rng.range_i64(-200 * UM, 200 * UM);
            let y = G * j + rng.range_i64(-200 * UM, 200 * UM);
            match rng.range_i64(0, 99) {
                0..=29 => (0..4)
                    .map(|k| {
                        (
                            true,
                            circle(x + (k % 2) * 500 * UM, y + (k / 2) * 500 * UM, 200 * UM),
                        )
                    })
                    .collect(),
                30..=54 => (0..3)
                    .map(|k| (true, circle(x + k * 450 * UM, y, 300 * UM)))
                    .collect(),
                55..=79 => vec![
                    (true, track(x, y, x + 700 * UM, y, 250 * UM)),
                    (
                        true,
                        track(x, y + 450 * UM, x + 700 * UM, y + 450 * UM, 250 * UM),
                    ),
                    (true, circle(x + 700 * UM, y + 225 * UM, 150 * UM)),
                ],
                _ => vec![
                    (true, annulus(x, y, 300 * UM, 150 * UM)),
                    (true, circle(x + 350 * UM, y, 250 * UM)),
                    (true, annulus(x + 700 * UM, y, 300 * UM, 150 * UM)),
                ],
            }
        }
    };
    let n = sink.estimate_items(target, seed, item(32));
    let cols = grid_cols(n);
    sink.drive(target, seed, item(cols), |k| {
        (true, circle(k as i64 * 600 * UM, -2 * MM, 200 * UM))
    });
}

/// Inner plane: one large dark region with 2-5 k clear (LPC) antipads at the
/// 1e6 scale: 2x2 BGA clusters, single vias, slots.
fn plane_antipads(sink: &mut Sink, target: usize, seed: u64) {
    const G: i64 = 6 * MM;
    let item = |cols: usize| {
        move |t: usize, rng: &mut SplitMix64| {
            let (i, j) = ((t % cols) as i64, (t / cols) as i64);
            let x = G * (i + 1) + rng.range_i64(-300 * UM, 300 * UM);
            let y = G * (j + 1) + rng.range_i64(-300 * UM, 300 * UM);
            match rng.range_i64(0, 99) {
                0..=44 => (0..4)
                    .map(|k| {
                        let jx = rng.range_i64(-120 * UM, 120 * UM);
                        let jy = rng.range_i64(-120 * UM, 120 * UM);
                        (
                            false,
                            circle(
                                x + (k % 2) * 2_200 * UM + jx,
                                y + (k / 2) * 2_200 * UM + jy,
                                MM,
                            ),
                        )
                    })
                    .collect(),
                45..=79 => {
                    let r = [900 * UM, 1_000 * UM, 1_100 * UM][rng.index(3)];
                    vec![(false, circle(x, y, r))]
                }
                _ => {
                    if rng.chance(50) {
                        vec![(false, track(x - MM, y, x + MM, y, 900 * UM))]
                    } else {
                        vec![(false, track(x, y - MM, x, y + MM, 900 * UM))]
                    }
                }
            }
        }
    };
    let n = sink.estimate_items(target, seed, item(32));
    let cols = grid_cols(n);
    let rows = n.div_ceil(cols) as i64;
    let (w, h) = ((cols as i64 + 1) * G + 2 * MM, (rows + 1) * G + 2 * MM);
    let notch = (h / 4).min(5 * MM);
    sink.add(
        true,
        region(&[
            (0, 0),
            (w, 0),
            (w, h),
            (2 * w / 3, h),
            (2 * w / 3, h - notch),
            (w / 3, h - notch),
            (w / 3, h),
            (0, h),
        ]),
    );
    sink.drive(target, seed, item(cols), |k| {
        (false, circle(G / 2 + k as i64 * 2_500 * UM, G / 3, MM))
    });
}

/// Step-and-repeat panel 4 x 6 of one 70 x 62 mm board (about 305 x 402 mm),
/// plus panel-rail tooling holes and fiducials that are not repeated.
fn panel_sr4x6(sink: &mut Sink, target: usize, seed: u64) {
    const CELL: i64 = 3 * MM;
    const BCOLS: usize = 22;
    const BROWS: usize = 20;
    const SX: i64 = 75 * MM;
    const SY: i64 = 66 * MM;
    const BW: i64 = 70 * MM;
    const BH: i64 = 62 * MM;
    const MARGIN: i64 = 5 * MM;
    let board_item = |t: usize, rng: &mut SplitMix64| -> Vec<Primitive> {
        let (ci, cj) = ((t % BCOLS) as i64, (t / BCOLS) as i64);
        let (x, y) = (2 * MM + CELL * ci, 2 * MM + CELL * cj);
        if rng.chance(70) {
            let mut v = Vec::new();
            let (mut px, mut py) = (x, y);
            for _ in 0..rng.range_i64(3, 5) {
                let (dx, dy) = dir8(rng.index(3), rng.range_i64(600 * UM, 1_200 * UM));
                v.push(track(px, py, px + dx, py + dy, 100 * UM));
                px += dx;
                py += dy;
            }
            v
        } else {
            vec![
                circle(x, y, 300 * UM),
                circle(x + 1_200 * UM, y, 300 * UM),
                track(x, y, x + 1_200 * UM, y, 100 * UM),
            ]
        }
    };
    // Board: as many items as fit in 1/24 of the budget (24 copies follow).
    let board_target = target / 24;
    let mut rng = SplitMix64::new(seed);
    let mut board: Vec<Primitive> = Vec::new();
    let mut board_edges = 0;
    for t in 0..BCOLS * BROWS {
        let prims = board_item(t, &mut rng);
        let e: usize = prims.iter().map(|p| sink.edges_of(p)).sum();
        if board_edges + e > board_target {
            break;
        }
        board_edges += e;
        board.extend(prims);
    }
    for cy in 0..6 {
        for cx in 0..4 {
            let (ox, oy) = (MARGIN + cx * SX, MARGIN + cy * SY);
            for p in &board {
                sink.add(true, translate(p, ox, oy));
            }
        }
    }
    // Rails: four tooling holes, then fiducials around the border.
    let (pw, ph) = (2 * MARGIN + 3 * SX + BW, 2 * MARGIN + 5 * SY + BH);
    let rails = [
        (3 * MM, 3 * MM),
        (pw - 3 * MM, 3 * MM),
        (pw - 3 * MM, ph - 3 * MM),
        (3 * MM, ph - 3 * MM),
    ];
    let rail_item = |t: usize, _rng: &mut SplitMix64| {
        if t < 4 {
            let (x, y) = rails[t];
            return vec![(true, annulus(x, y, 1_600 * UM, 1_000 * UM))];
        }
        let k = (t - 4) as i64;
        let per_side = (pw - 20 * MM) / (5 * MM);
        let lane = k / per_side;
        let pos = 10 * MM + (k % per_side) * 5 * MM;
        let ring = lane / 2;
        let y = if lane % 2 == 0 {
            1_500 * UM + ring * MM
        } else {
            ph - 1_500 * UM - ring * MM
        };
        vec![(true, circle(pos, y, 500 * UM))]
    };
    sink.drive(target, seed ^ 0xFA11, rail_item, |k| {
        (true, circle(10 * MM + k as i64 * 2 * MM, ph / 2, 500 * UM))
    });
}

fn translate(p: &Primitive, dx: i64, dy: i64) -> Primitive {
    let m = |q: &Pt| pt(q.x + dx, q.y + dy);
    match p {
        Primitive::Track { a, b, r } => Primitive::Track {
            a: m(a),
            b: m(b),
            r: *r,
        },
        Primitive::Circle { c, r } => Primitive::Circle { c: m(c), r: *r },
        Primitive::Annulus { c, r_out, r_in } => Primitive::Annulus {
            c: m(c),
            r_out: *r_out,
            r_in: *r_in,
        },
        Primitive::Region { pts } => Primitive::Region {
            pts: pts.iter().map(m).collect(),
        },
    }
}

#[derive(Clone, Copy)]
enum Stop {
    Edges(usize),
    Strokes(usize),
}

/// Painted pour: overlapping hatch rows (pitch 0.15 mm, stroke width 0.2 mm);
/// each row is split into runs by clearance gaps, each run is one continuous
/// D01 sequence of short strokes (0.20-0.30 mm), 10-60 strokes per run.
fn painted(sink: &mut Sink, stop: Stop, seed: u64) {
    const R: i64 = 100 * UM;
    const PITCH: i64 = 150 * UM;
    let n_est = match stop {
        Stop::Strokes(n) => n,
        Stop::Edges(t) => t / sink.edges_of(&track(0, 0, 250 * UM, 0, R)).max(1),
    };
    // Square pour: area = strokes x stroke length x pitch, plus ~12 % gaps.
    let w = ((n_est as u128 * (250 * UM) as u128 * PITCH as u128 * 112 / 100).isqrt() as i64)
        .max(5 * MM);
    let mut rng = SplitMix64::new(seed);
    let mut strokes = 0usize;
    let done = |edges: usize, strokes: usize| match stop {
        Stop::Edges(t) => edges >= t,
        Stop::Strokes(n) => strokes >= n,
    };
    if done(sink.edges, strokes) {
        return;
    }
    'rows: for j in 0i64.. {
        let y = j * PITCH;
        let mut x = rng.range_i64(0, 300 * UM);
        while x < w {
            for _ in 0..rng.range_i64(10, 60) {
                let len = rng.range_i64(200 * UM, 300 * UM);
                sink.add(true, track(x, y, x + len, y, R));
                strokes += 1;
                x += len;
                if done(sink.edges, strokes) {
                    break 'rows;
                }
                if x >= w {
                    break;
                }
            }
            x += rng.range_i64(600 * UM, 1_500 * UM);
        }
    }
}

/// 1.2 m flex strip: parallel tracks along the strip as continuous D01
/// sequences with a shallow zig-zag, finger regions and pads at both ends.
/// Coordinates exceed the i32 engine range (the "i32 out-of-range" path).
fn flex_strip(sink: &mut Sink, target: usize, seed: u64) {
    const LEN: i64 = 1_200 * MM;
    const R: i64 = 50 * UM;
    let per = sink.edges_of(&track(0, 0, MM, 0, R)).max(1);
    let n_est = (target / per).max(4);
    let nt = (n_est / 8).isqrt().clamp(2, 60) as i64;
    let ns = n_est.div_ceil(nt as usize).max(2) as i64;
    let pitch = (24 * MM / nt).min(400 * UM);
    let (x0, x1) = (5 * MM, LEN - 5 * MM);
    let mut rng = SplitMix64::new(seed);
    'tracks: for t in 0i64..10_000 {
        let yt = 3 * MM + t * pitch;
        let amp = pitch / 4;
        let phase = rng.range_i64(0, 3);
        sink.add(
            true,
            rect(x0 - 3 * MM, yt - 100 * UM, x0 - MM, yt + 100 * UM),
        );
        sink.add(true, circle(x0, yt, 150 * UM));
        let (mut px, mut py) = (x0, yt);
        for k in 1..=ns {
            let x = x0 + (x1 - x0) * k / ns;
            let y = yt + amp * [0, 1, 0, -1][((k + phase) % 4) as usize];
            sink.add(true, track(px, py, x, y, R));
            (px, py) = (x, y);
            if sink.edges >= target {
                break 'tracks;
            }
        }
        sink.add(true, circle(x1, yt, 150 * UM));
        sink.add(
            true,
            rect(x1 + MM, yt - 100 * UM, x1 + 3 * MM, yt + 100 * UM),
        );
        if sink.edges >= target {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Simple stand-in for the harness E6 model: 64 edges per arc circle.
    struct Fixed;

    impl EdgeModel for Fixed {
        fn edges(&self, p: &Primitive) -> usize {
            match p {
                Primitive::Track { a, b, .. } if a != b => 66,
                Primitive::Track { .. } | Primitive::Circle { .. } => 64,
                Primitive::Annulus { .. } => 128,
                Primitive::Region { pts } => pts.len(),
            }
        }
    }

    fn edges(c: &LayerCorpus) -> usize {
        c.positive
            .iter()
            .chain(c.clear.iter())
            .map(|p| Fixed.edges(p))
            .sum()
    }

    #[test]
    fn same_seed_same_corpus_and_different_seed_differs() {
        for f in Family::ALL {
            let a = generate(
                f,
                20_000,
                ORIGIN_OFFSET_NM,
                Resolution::Nm1,
                f.seed(),
                &Fixed,
            );
            let b = generate(
                f,
                20_000,
                ORIGIN_OFFSET_NM,
                Resolution::Nm1,
                f.seed(),
                &Fixed,
            );
            let c = generate(
                f,
                20_000,
                ORIGIN_OFFSET_NM,
                Resolution::Nm1,
                f.seed() + 100,
                &Fixed,
            );
            assert_eq!(a, b, "{}", f.name());
            assert_ne!(a, c, "{}", f.name());
        }
        assert_eq!(
            painted_pour_strokes(500, STROKES_SEED),
            painted_pour_strokes(500, STROKES_SEED)
        );
        assert_ne!(
            painted_pour_strokes(500, STROKES_SEED),
            painted_pour_strokes(500, STROKES_SEED + 1)
        );
    }

    #[test]
    fn edge_targets_within_five_percent() {
        for f in Family::ALL {
            for target in [10_000, 100_000] {
                let c = generate(
                    f,
                    target,
                    ORIGIN_OFFSET_NM,
                    Resolution::Nm1,
                    f.seed(),
                    &Fixed,
                );
                let e = edges(&c);
                assert!(
                    e * 100 >= target * 95 && e * 100 <= target * 105,
                    "{} target {target}: {e}",
                    f.name()
                );
            }
        }
    }

    #[test]
    fn tenth_nm_group_is_exactly_ten_times_the_nm_group() {
        let a = generate(
            Family::PadFlashUnion,
            10_000,
            ORIGIN_OFFSET_NM,
            Resolution::Nm1,
            1,
            &Fixed,
        );
        let b = generate(
            Family::PadFlashUnion,
            10_000,
            ORIGIN_OFFSET_NM,
            Resolution::Nm0_1,
            1,
            &Fixed,
        );
        let scaled: Vec<Primitive> = a
            .positive
            .iter()
            .map(|p| match p {
                Primitive::Circle { c, r } => Primitive::Circle {
                    c: pt(c.x * 10, c.y * 10),
                    r: r * 10,
                },
                Primitive::Track { a, b, r } => Primitive::Track {
                    a: pt(a.x * 10, a.y * 10),
                    b: pt(b.x * 10, b.y * 10),
                    r: r * 10,
                },
                Primitive::Annulus { c, r_out, r_in } => Primitive::Annulus {
                    c: pt(c.x * 10, c.y * 10),
                    r_out: r_out * 10,
                    r_in: r_in * 10,
                },
                Primitive::Region { pts } => Primitive::Region {
                    pts: pts.iter().map(|q| pt(q.x * 10, q.y * 10)).collect(),
                },
            })
            .collect();
        assert_eq!(scaled, b.positive);
    }

    #[test]
    fn offsets_put_both_signs_in_play_and_strokes_form_runs() {
        let c = generate(
            Family::FlexStrip1200mm,
            10_000,
            ORIGIN_OFFSET_NM,
            Resolution::Nm1,
            3,
            &Fixed,
        );
        let Primitive::Track { a, .. } = c
            .positive
            .iter()
            .find(|p| matches!(p, Primitive::Track { .. }))
            .unwrap()
        else {
            unreachable!()
        };
        assert!(a.x > ORIGIN_OFFSET_NM && a.y < -ORIGIN_OFFSET_NM + 30 * MM);
        let strokes = painted_pour_strokes(2_000, STROKES_SEED);
        assert_eq!(strokes.len(), 2_000);
        let runs = track_polylines(&strokes);
        assert!(runs.len() < strokes.len() / 5, "{} runs", runs.len());
        assert_eq!(runs.iter().map(|(p, _)| p.len() - 1).sum::<usize>(), 2_000);
    }
}
