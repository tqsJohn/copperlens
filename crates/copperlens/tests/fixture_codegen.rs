//! fixture codegen 与漂移检查：生成 fixtures/generated/{gerber,excellon,packages} 三个 set 的全部文件与
//! 各自的 MANIFEST.tsv（这 3 个 set 只由本文件生成，禁止手改；其他任务新建自己的 set 与生成测试）。
//!
//! - Gerber 用 gerber-types 0.7 构建命令并序列化；Excellon 与 gbrjob 用测试内字符串模板
//! - 坐标一律以整数 nm 给出，生成过程不做浮点运算；gerber-types 的 aperture 尺寸、SR 步距与宏参数
//!   类型是 f64，只传 Display 输出与十进制字面量逐字相同的值（见 dec），MANIFEST notes 中注明
//! - gerber-types 0.7 把 ApertureBlock::Open 写成 `%AB<n>*%`（缺 D 前缀），AB 开始行改用模板
//! - zip：条目按名称字节序、Deflated、时间戳 1980-01-01 00:00:00、权限 0o644、System::Unix，
//!   不随宿主平台变化
//! - 默认逐文件与磁盘字节比较，并检查这 3 个 set 下没有多余文件（不检查其他 set）；
//!   COPPERLENS_BLESS=1 时先写盘并删除这 3 个 set 下的多余文件，再做同样的比较

use gerber_types::{
    Aperture, ApertureAttribute, ApertureDefinition, ApertureFunction, ApertureMacro,
    AttributeDeletionCriterion, Circle, CirclePrimitive, Command, CommentContent, CoordinateFormat,
    CoordinateMode, CoordinateNumber, CoordinateOffset, Coordinates, DCode, ExtendedCode,
    ExtendedPosition, FileAttribute, FileFunction, FilePolarity, GCode, GenerationSoftware,
    GerberCode, GerberDate, Ident, ImageName, ImagePolarity, InterpolationMode, MCode,
    MacroDecimal, MacroInteger, Net, ObjectAttribute, Operation, OutlinePrimitive, Polarity,
    Polygon, PolygonPrimitive, Position, Profile, QuadrantMode, Rectangular, SmdPadType,
    StepAndRepeat, Unit, ZeroOmission,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, System, ZipArchive, ZipWriter};

/// 本文件负责的 set（相对 fixtures/）；漂移检查只覆盖这 3 个目录
const SETS: [&str; 3] = [
    "generated/gerber",
    "generated/excellon",
    "generated/packages",
];
const MANIFEST_HEADER: &str = "path\torigin\tlicense\tsha256\tgenerator\tnotes\n";
/// 所有生成物中出现的日期都冻结为这个值（PII 扫描只放行它）
const FROZEN_DATE: &str = "2000-01-01T00:00:00+00:00";
/// 写进每个 Gerber 文件 MANIFEST notes 的 f64 说明
const F64_NOTE: &str = "f64 aperture parameters print exactly as their decimal literals";

const MM_NM: i64 = 1_000_000;
const INCH_NM: i64 = 25_400_000;

/// 坐标点（整数 nm）
type Pt = (i64, i64);

/// 一个 set 的内容：相对 set 目录的路径（/ 分隔）→ (文件字节, MANIFEST notes)
type SetFiles = BTreeMap<String, (Vec<u8>, String)>;

#[test]
fn generated_fixtures_match_codegen() {
    let root = fixtures_dir();
    let expected = generate_all();
    if std::env::var("COPPERLENS_BLESS").unwrap_or_default() == "1" {
        bless(&root, &expected);
    }
    let problems = drift(&root, &expected);
    assert!(
        problems.is_empty(),
        "generated fixtures drifted from fixture_codegen.rs:\n{}\n\
         (review the change, then regenerate with COPPERLENS_BLESS=1)",
        problems.join("\n")
    );
}

#[test]
fn generate_all_is_deterministic() {
    let first = generate_all();
    let second = generate_all();
    assert_eq!(
        first.keys().collect::<Vec<_>>(),
        second.keys().collect::<Vec<_>>()
    );
    for (path, bytes) in &first {
        assert!(second[path] == *bytes, "{path} differs between two calls");
    }
}

#[test]
fn package_zips_are_sorted_dated_1980_and_mirror_dirs() {
    let all = generate_all();
    for (style, count) in [("kicad-style", 9), ("altium-style", 8), ("eagle-style", 6)] {
        let prefix = format!("generated/packages/{style}/");
        let dir: BTreeMap<&str, &[u8]> = all
            .iter()
            .filter_map(|(path, bytes)| {
                let name = path.strip_prefix(prefix.as_str())?;
                Some((name, bytes.as_slice()))
            })
            .collect();
        let zip_bytes = &all[&format!("generated/packages/{style}.zip")];
        let mut archive =
            ZipArchive::new(Cursor::new(zip_bytes.as_slice())).expect("open generated zip");
        assert_eq!(archive.len(), count, "{style}.zip entry count");

        let mut names = Vec::new();
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).expect("read zip entry");
            let name = entry.name().expect("zip entry name").into_owned();
            let label = format!("{style}.zip!/{name}");
            assert_eq!(entry.compression(), CompressionMethod::Deflated, "{label}");
            assert_eq!(entry.last_modified(), Some(DateTime::default()), "{label}");
            assert_eq!(entry.unix_mode(), Some(0o100_644), "{label}");
            let mut content = Vec::new();
            entry
                .read_to_end(&mut content)
                .expect("decompress zip entry");
            assert_eq!(
                dir.get(name.as_str()).copied(),
                Some(content.as_slice()),
                "{label} differs from {style}/{name}"
            );
            names.push(name);
        }
        let expected: Vec<&str> = dir.keys().copied().collect();
        assert_eq!(
            names, expected,
            "{style}.zip entries must be the directory files in byte order"
        );
    }
}

/// golden 与断言依赖的样例特征（TASK-009 / TASK-014 / TASK-015 / TASK-016）；改动后须重新 BLESS 对应 golden。
/// 在内存中的生成结果上断言，不读磁盘，避免与 BLESS 写盘竞争
#[test]
fn sample_features() {
    let all = generate_all();
    let text = |path: &str| generated_text(&all, path);

    // kicad-style 外形闭合：首个 D02 坐标等于最后一个 D01 终点，包围盒 100 × 80 mm（FS 4.6 mm：整数即 nm）
    let edge = text("generated/packages/kicad-style/board-Edge_Cuts.gbr");
    assert!(edge.contains("%TF.FileFunction,Profile,NP*%"));
    assert!(edge.contains("%FSLAX46Y46*%") && edge.contains("%MOMM*%"));
    let ops = operations(edge);
    let first_move = ops
        .iter()
        .find(|op| op.2 == 2)
        .expect("Edge_Cuts has a D02");
    let last_draw = ops
        .iter()
        .rev()
        .find(|op| op.2 == 1)
        .expect("Edge_Cuts has a D01");
    assert_eq!((first_move.0, first_move.1), (last_draw.0, last_draw.1));
    let xs = ops.iter().map(|op| op.0);
    let ys = ops.iter().map(|op| op.1);
    let width = xs.clone().max().expect("x") - xs.min().expect("x");
    let height = ys.clone().max().expect("y") - ys.min().expect("y");
    assert_eq!((width, height), (100 * MM_NM, 80 * MM_NM));

    // kicad-style PTH：M48 头定义 T01C…，体内选 T01 后紧跟钻孔坐标
    let pth: Vec<&str> = text("generated/packages/kicad-style/board-PTH.drl")
        .lines()
        .collect();
    let header_end = pth.iter().position(|l| *l == "%").expect("PTH header end");
    assert!(pth[..header_end].iter().any(|l| l.starts_with("T01C")));
    let select = header_end
        + pth[header_end..]
            .iter()
            .position(|l| *l == "T01")
            .expect("T01 selected in the PTH body");
    assert!(pth.get(select + 1).is_some_and(|l| l.starts_with('X')));

    // altium-style TXT 头：METRIC,LZ 与 ;FILE_FORMAT=4:4
    let txt_header: Vec<&str> = text("generated/packages/altium-style/board.TXT")
        .lines()
        .take_while(|l| *l != "%")
        .collect();
    assert!(txt_header.contains(&"METRIC,LZ"));
    assert!(txt_header.contains(&";FILE_FORMAT=4:4"));

    // eagle-style：没有板框层，Gerber 语法 job 不含 Size
    let eagle: Vec<(&String, &Vec<u8>)> = all
        .iter()
        .filter(|(path, _)| path.starts_with("generated/packages/eagle-style/"))
        .collect();
    assert_eq!(eagle.len(), 6);
    for (path, bytes) in eagle {
        assert!(!contains(bytes, b"FileFunction,Profile"), "{path}");
    }
    assert!(!contains(
        text("generated/packages/eagle-style/board.gbrjob").as_bytes(),
        b"Size"
    ));
}

#[test]
fn excellon_number_helpers_follow_zero_modes() {
    // LZ 保留前导零、省略尾零；TZ 保留尾零、省略前导零（与 Gerber FS 的 L 含义相反）
    assert_eq!(digits(185_225_000, MM_NM, 4, 4, Zeros::Lz), "0185225");
    assert_eq!(digits(30 * MM_NM, MM_NM, 4, 4, Zeros::Lz), "003");
    assert_eq!(digits(12_500_000, MM_NM, 3, 3, Zeros::Tz), "12500");
    assert_eq!(digits(INCH_NM / 2, INCH_NM, 2, 4, Zeros::Lz), "005");
    assert_eq!(digits(-5 * MM_NM, MM_NM, 3, 3, Zeros::Tz), "-5000");
    assert_eq!(decimal(-100 * MM_NM), "-100.0");
    assert_eq!(decimal(62_540_000), "62.54");
}

/// 生成全部文件；键为相对 fixtures/ 的路径（/ 分隔）
fn generate_all() -> BTreeMap<String, Vec<u8>> {
    let mut all = BTreeMap::new();
    for (set, files) in SETS
        .into_iter()
        .zip([gerber_set(), excellon_set(), packages_set()])
    {
        all.insert(format!("{set}/MANIFEST.tsv"), manifest(&files));
        for (path, (bytes, _)) in files {
            all.insert(format!("{set}/{path}"), bytes);
        }
    }
    all
}

/// MANIFEST.tsv：表头 + 按路径字节序排列的行（sha256 由 sha2 计算）
fn manifest(files: &SetFiles) -> Vec<u8> {
    let mut text = String::from(MANIFEST_HEADER);
    for (path, (bytes, notes)) in files {
        assert!(
            !notes.contains(['\t', '\n', '\r']),
            "notes of {path} must stay on one TSV cell"
        );
        text.push_str(&format!(
            "{path}\tgenerated\tMIT\t{}\tfixture_codegen\t{notes}\n",
            sha256_hex(bytes)
        ));
    }
    text.into_bytes()
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

// ---------------------------------------------------------------------------------------------
// Gerber 构建
// ---------------------------------------------------------------------------------------------

/// Gerber 文件构建器：每条命令立即用 gerber-types 序列化到 out；坐标以整数 nm 传入
struct Gerber {
    unit: Unit,
    decimal: u8,
    format: CoordinateFormat,
    out: Vec<u8>,
}

impl Gerber {
    /// FS 固定为 LA（省略前导零、绝对坐标）
    fn new(unit: Unit, integer: u8, decimal: u8) -> Self {
        Gerber {
            unit,
            decimal,
            format: CoordinateFormat::new(
                ZeroOmission::Leading,
                CoordinateMode::Absolute,
                integer,
                decimal,
            ),
            out: Vec::new(),
        }
    }

    fn cmd(&mut self, command: impl Into<Command>) -> &mut Self {
        command
            .into()
            .serialize(&mut self.out)
            .expect("serialize Gerber command");
        self
    }

    /// 模板行：gerber-types 无法按规范写出的命令原样写出
    fn raw(&mut self, line: &str) -> &mut Self {
        self.out.extend_from_slice(line.as_bytes());
        self.out.push(b'\n');
        self
    }

    fn comment(&mut self, text: &str) -> &mut Self {
        self.cmd(GCode::Comment(CommentContent::String(text.to_owned())))
    }

    fn fs(&mut self) -> &mut Self {
        let format = self.format;
        self.cmd(format)
    }

    fn mo(&mut self) -> &mut Self {
        let unit = self.unit;
        self.cmd(unit)
    }

    fn tf(&mut self, attribute: FileAttribute) -> &mut Self {
        self.cmd(attribute)
    }

    fn ta(&mut self, function: ApertureFunction) -> &mut Self {
        self.cmd(ApertureAttribute::ApertureFunction(function))
    }

    fn td(&mut self) -> &mut Self {
        self.cmd(ExtendedCode::DeleteAttribute(
            AttributeDeletionCriterion::AllApertureAndObjectAttributes,
        ))
    }

    fn net(&mut self, name: &str) -> &mut Self {
        self.cmd(ExtendedCode::ObjectAttribute(ObjectAttribute::Net(
            Net::Connected(vec![name.to_owned()]),
        )))
    }

    fn ad(&mut self, code: i32, aperture: Aperture) -> &mut Self {
        self.cmd(ApertureDefinition::new(code, aperture))
    }

    fn lp(&mut self, polarity: Polarity) -> &mut Self {
        self.cmd(polarity)
    }

    fn aperture(&mut self, code: i32) -> &mut Self {
        self.cmd(DCode::SelectAperture(code))
    }

    fn linear(&mut self) -> &mut Self {
        self.cmd(GCode::InterpolationMode(InterpolationMode::Linear))
    }

    fn multi_quadrant(&mut self) -> &mut Self {
        self.cmd(GCode::QuadrantMode(QuadrantMode::Multi))
    }

    /// nm → CoordinateNumber（文件单位的 1e-6：mm 文件即 nm，inch 文件即 µin = 25.4 nm）；
    /// 断言换算与 FS 小数位都不需要舍入
    fn number(&self, nm: i64) -> CoordinateNumber {
        let micro = match self.unit {
            Unit::Millimeters => nm,
            Unit::Inches => {
                assert_eq!(nm % 254, 0, "{nm} nm is not a multiple of 0.00001 in");
                nm / 254 * 10
            }
        };
        let step = 10_i64.pow(u32::from(6 - self.decimal));
        assert_eq!(
            micro % step,
            0,
            "{nm} nm needs more than {} decimals",
            self.decimal
        );
        CoordinateNumber::new(micro)
    }

    /// 两个坐标总是同时写出（不依赖模态坐标）
    fn coords(&self, (x, y): Pt) -> Coordinates {
        Coordinates::new(self.number(x), self.number(y), self.format)
    }

    fn move_to(&mut self, p: Pt) -> &mut Self {
        let coords = self.coords(p);
        self.cmd(DCode::Operation(Operation::Move(Some(coords))))
    }

    fn line_to(&mut self, p: Pt) -> &mut Self {
        let coords = self.coords(p);
        self.cmd(DCode::Operation(Operation::Interpolate(Some(coords), None)))
    }

    /// 圆弧到 p，圆心 = 当前点 + offset；之后恢复 G01
    fn arc_to(&mut self, mode: InterpolationMode, p: Pt, (i, j): Pt) -> &mut Self {
        let coords = self.coords(p);
        let offset = CoordinateOffset::new(self.number(i), self.number(j), self.format);
        self.cmd(GCode::InterpolationMode(mode))
            .cmd(DCode::Operation(Operation::Interpolate(
                Some(coords),
                Some(offset),
            )))
            .linear()
    }

    fn flash(&mut self, p: Pt) -> &mut Self {
        let coords = self.coords(p);
        self.cmd(DCode::Operation(Operation::Flash(Some(coords))))
    }

    fn flashes(&mut self, points: &[Pt]) -> &mut Self {
        for p in points {
            self.flash(*p);
        }
        self
    }

    /// 折线：首点 D02，其余 D01（调用方已设 G01）
    fn path(&mut self, points: &[Pt]) -> &mut Self {
        self.move_to(points[0]);
        for p in &points[1..] {
            self.line_to(*p);
        }
        self
    }

    /// G36 / G37 区域：轮廓必须闭合
    fn region(&mut self, contour: &[Pt]) -> &mut Self {
        assert_eq!(
            contour.first(),
            contour.last(),
            "region contour must be closed"
        );
        self.cmd(GCode::RegionMode(true))
            .path(contour)
            .cmd(GCode::RegionMode(false))
    }

    /// 写 M02 并返回文件字节
    fn finish(&mut self) -> Vec<u8> {
        self.cmd(MCode::EndOfFile);
        std::mem::take(&mut self.out)
    }
}

/// 十进制字面量 → f64：gerber-types 用 `{}` 输出 f64 参数，断言输出与字面量逐字相同
fn dec(literal: &str) -> f64 {
    let value: f64 = literal.parse().unwrap_or_else(|e| panic!("{literal}: {e}"));
    assert_eq!(
        value.to_string(),
        literal,
        "{literal} does not print back as itself"
    );
    value
}

fn circle(d: &str) -> Aperture {
    Aperture::Circle(Circle::new(dec(d)))
}

fn rect(x: &str, y: &str) -> Aperture {
    Aperture::Rectangle(Rectangular::new(dec(x), dec(y)))
}

fn obround(x: &str, y: &str) -> Aperture {
    Aperture::Obround(Rectangular::new(dec(x), dec(y)))
}

fn polygon(d: &str, vertices: u8) -> Aperture {
    Aperture::Polygon(Polygon::new(dec(d), vertices))
}

fn macro_aperture(name: &str, args: &[&str]) -> Aperture {
    let args = args.iter().map(|a| MacroDecimal::Value(dec(a))).collect();
    Aperture::Macro(name.to_owned(), Some(args))
}

/// 微米坐标 → nm
const fn um(x: i64, y: i64) -> Pt {
    (x * 1000, y * 1000)
}

/// mil（0.001 in）坐标 → nm
const fn mil(x: i64, y: i64) -> Pt {
    (x * 25_400, y * 25_400)
}

fn copper(layer: i32, pos: ExtendedPosition) -> FileFunction {
    FileFunction::Copper {
        layer,
        pos,
        copper_type: None,
    }
}

fn frozen_date() -> GerberDate {
    GerberDate::parse_from_rfc3339(FROZEN_DATE).expect("frozen date is RFC 3339")
}

// ---------------------------------------------------------------------------------------------
// fixtures/generated/gerber
// ---------------------------------------------------------------------------------------------

/// copperlens 合成单文件样例的文件头：function 为 None 时不写任何 X2 属性（X1 文件）
fn synthetic(
    unit: Unit,
    integer: u8,
    decimal: u8,
    title: &str,
    function: Option<FileFunction>,
) -> Gerber {
    let mut g = Gerber::new(unit, integer, decimal);
    g.comment(&format!("copperlens synthetic fixture: {title}"));
    if let Some(function) = function {
        g.tf(FileAttribute::GenerationSoftware(GenerationSoftware::new(
            "copperlens",
            "fixture_codegen",
            None,
        )))
        .tf(FileAttribute::FileFunction(function))
        .tf(FileAttribute::FilePolarity(FilePolarity::Positive));
    }
    g.fs().mo().lp(Polarity::Dark).linear();
    g
}

fn copper_top_mm(title: &str) -> Gerber {
    synthetic(
        Unit::Millimeters,
        4,
        6,
        title,
        Some(copper(1, ExtendedPosition::Top)),
    )
}

fn gerber_set() -> SetFiles {
    let note = |text: &str| format!("{text}; {F64_NOTE}");
    BTreeMap::from([
        (
            "x2-copper-top-mm.gbr".to_owned(),
            (
                x2_copper_top_mm(),
                note("X2 Copper,L1,Top mm FS 4.6: C/R/O/P apertures, D01/D02/D03, G36/G37 region, G75 with G02/G03 arcs"),
            ),
        ),
        (
            "x2-profile-mm.gbr".to_owned(),
            (
                x2_profile_mm(),
                note("X2 Profile,NP: closed 50 x 30 mm outline drawn with a 0.1 mm line"),
            ),
        ),
        (
            "x1-copper-inch.gbr".to_owned(),
            (
                x1_copper_inch(),
                note("X1 without attributes, inch FS 2.5 (low resolution)"),
            ),
        ),
        (
            "polarity-lpd-lpc.gbr".to_owned(),
            (
                polarity_lpd_lpc(),
                note("alternating LPD/LPC: dark square, clear circle, dark square, clear line, dark region"),
            ),
        ),
        (
            "step-repeat-3x2.gbr".to_owned(),
            (
                step_repeat_3x2(),
                note("SR X3 Y2 I5.5 J4.25 around a flash and a draw; SR steps are f64 literals too"),
            ),
        ),
        (
            "aperture-macro-rot30.gbr".to_owned(),
            (
                aperture_macro_rot30(),
                note("AM with comment, circle and outline primitives rotated 30 degrees; macro decimals are f64 literals too"),
            ),
        ),
        (
            "block-aperture.gbr".to_owned(),
            (
                block_aperture(),
                note("AB block D100 holding a D10 flash and a draw, top level flashes D100 only; the AB open line is a string template because gerber-types 0.7 writes %AB<n>*% without the D prefix"),
            ),
        ),
    ])
}

fn x2_copper_top_mm() -> Vec<u8> {
    let mut g = copper_top_mm("X2 copper top, mm");
    g.ta(ApertureFunction::Conductor)
        .ad(10, circle("0.25"))
        .ta(ApertureFunction::SmdPad(SmdPadType::CopperDefined))
        .ad(11, rect("1.5", "1"))
        .ta(ApertureFunction::ComponentPad)
        .ad(12, obround("1.2", "2"))
        .ad(13, polygon("1.8", 6))
        .td()
        .aperture(10)
        .path(&[um(2_000, 2_000), um(12_000, 2_000), um(12_000, 8_000)])
        .multi_quadrant()
        .arc_to(
            InterpolationMode::ClockwiseCircular,
            um(16_000, 12_000),
            um(4_000, 0),
        )
        .arc_to(
            InterpolationMode::CounterclockwiseCircular,
            um(20_000, 16_000),
            um(0, 4_000),
        )
        .aperture(11)
        .flash(um(2_000, 15_000))
        .aperture(12)
        .flash(um(6_000, 15_000))
        .aperture(13)
        .flash(um(10_000, 15_000))
        .region(&[
            um(14_000, 2_000),
            um(20_000, 2_000),
            um(20_000, 6_000),
            um(14_000, 6_000),
            um(14_000, 2_000),
        ])
        .finish()
}

fn x2_profile_mm() -> Vec<u8> {
    let mut g = synthetic(
        Unit::Millimeters,
        4,
        6,
        "X2 board profile, mm",
        Some(FileFunction::Profile(Some(Profile::NonPlated))),
    );
    g.ta(ApertureFunction::Profile)
        .ad(10, circle("0.1"))
        .td()
        .aperture(10)
        .path(&[
            um(0, 0),
            um(50_000, 0),
            um(50_000, 30_000),
            um(0, 30_000),
            um(0, 0),
        ])
        .finish()
}

fn x1_copper_inch() -> Vec<u8> {
    let mut g = synthetic(Unit::Inches, 2, 5, "X1 copper, inch, FS 2.5", None);
    g.ad(10, circle("0.01"))
        .ad(11, rect("0.06", "0.06"))
        .ad(12, circle("0.06"))
        .aperture(10)
        .path(&[mil(100, 100), mil(500, 100), mil(500, 300)])
        .aperture(11)
        .flash(mil(100, 100))
        .aperture(12)
        .flash(mil(500, 300))
        .finish()
}

fn polarity_lpd_lpc() -> Vec<u8> {
    let mut g = copper_top_mm("alternating dark and clear polarity");
    g.ad(10, rect("10", "10"))
        .ad(11, circle("4"))
        .ad(12, rect("2", "2"))
        .ad(13, circle("0.5"))
        .aperture(10)
        .flash(um(10_000, 10_000))
        .lp(Polarity::Clear)
        .aperture(11)
        .flash(um(10_000, 10_000))
        .lp(Polarity::Dark)
        .aperture(12)
        .flash(um(10_000, 10_000))
        .lp(Polarity::Clear)
        .aperture(13)
        .path(&[um(6_000, 6_000), um(14_000, 6_000)])
        .lp(Polarity::Dark)
        .region(&[
            um(20_000, 5_000),
            um(26_000, 5_000),
            um(26_000, 11_000),
            um(20_000, 11_000),
            um(20_000, 5_000),
        ])
        .finish()
}

fn step_repeat_3x2() -> Vec<u8> {
    let mut g = copper_top_mm("step and repeat 3 x 2");
    g.ad(10, circle("1"))
        .ad(11, circle("0.2"))
        .cmd(StepAndRepeat::Open {
            repeat_x: 3,
            repeat_y: 2,
            distance_x: dec("5.5"),
            distance_y: dec("4.25"),
        })
        .aperture(10)
        .flash(um(1_000, 1_000))
        .aperture(11)
        .path(&[um(500, 2_500), um(3_500, 2_500)])
        .cmd(StepAndRepeat::Close)
        .finish()
}

fn aperture_macro_rot30() -> Vec<u8> {
    let point = |x: &str, y: &str| (MacroDecimal::Value(dec(x)), MacroDecimal::Value(dec(y)));
    let rot30 = ApertureMacro::new("ROT30PAD")
        .add_content("synthetic rotated pad")
        .add_content(
            CirclePrimitive::new(MacroDecimal::Variable(1))
                .centered_at(point("1", "0"))
                .with_angle(MacroDecimal::Value(dec("30"))),
        )
        .add_content(
            OutlinePrimitive::from_points(vec![
                point("-1", "-0.5"),
                point("1", "-0.5"),
                point("1", "0.5"),
                point("-1", "0.5"),
                point("-1", "-0.5"),
            ])
            .with_angle(MacroDecimal::Value(dec("30"))),
        );
    let mut g = copper_top_mm("aperture macro rotated 30 degrees");
    g.cmd(rot30)
        .ad(10, macro_aperture("ROT30PAD", &["0.6"]))
        .aperture(10)
        .flashes(&[um(5_000, 5_000), um(10_000, 5_000)])
        .finish()
}

fn block_aperture() -> Vec<u8> {
    let mut g = copper_top_mm("block aperture");
    g.ad(10, circle("0.8"))
        .ad(11, circle("0.2"))
        .raw("%ABD100*%")
        .aperture(10)
        .flash(um(0, 0))
        .aperture(11)
        .path(&[um(-1_000, -1_000), um(1_000, -1_000)])
        .cmd(gerber_types::ApertureBlock::Close)
        .aperture(100)
        .flashes(&[um(5_000, 5_000), um(10_000, 5_000), um(15_000, 5_000)])
        .finish()
}

// ---------------------------------------------------------------------------------------------
// Excellon 模板
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Zeros {
    /// 保留前导零，省略尾零
    Lz,
    /// 保留尾零，省略前导零
    Tz,
}

/// 固定位数的 Excellon 坐标：unit_nm 为 1 个文件单位的 nm 数，int:dec 为位数；断言不需要舍入、不溢出
fn digits(nm: i64, unit_nm: i64, int: u32, dec: u32, zeros: Zeros) -> String {
    let scaled = nm * 10_i64.pow(dec);
    assert_eq!(scaled % unit_nm, 0, "{nm} nm is off the {int}:{dec} grid");
    let value = scaled / unit_nm;
    let width = (int + dec) as usize;
    let padded = format!("{:0width$}", value.abs());
    assert_eq!(padded.len(), width, "{nm} nm overflows {int}:{dec}");
    let kept = match zeros {
        Zeros::Lz => padded.trim_end_matches('0'),
        Zeros::Tz => padded.trim_start_matches('0'),
    };
    let sign = if value < 0 { "-" } else { "" };
    format!("{sign}{}", if kept.is_empty() { "0" } else { kept })
}

/// 十进制 mm 坐标：总带小数点、至少一位小数、去掉多余尾零（如 140.0、62.54、-100.0）
fn decimal(nm: i64) -> String {
    let sign = if nm < 0 { "-" } else { "" };
    let abs = nm.abs();
    let frac = format!("{:06}", abs % MM_NM);
    let frac = frac.trim_end_matches('0');
    format!(
        "{sign}{}.{}",
        abs / MM_NM,
        if frac.is_empty() { "0" } else { frac }
    )
}

/// 逐行拼接文本（LF 行尾，末行也带换行）
fn text_lines<S: AsRef<str>>(lines: impl IntoIterator<Item = S>) -> Vec<u8> {
    let mut out = String::new();
    for line in lines {
        out.push_str(line.as_ref());
        out.push('\n');
    }
    out.into_bytes()
}

/// 每个点一行 X…Y…
fn drill_hits(points: &[Pt], number: impl Fn(i64) -> String) -> Vec<String> {
    points
        .iter()
        .map(|&(x, y)| format!("X{}Y{}", number(x), number(y)))
        .collect()
}

fn owned(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|l| (*l).to_owned()).collect()
}

/// KiCad 风格钻孔文件中的一把刀
struct KicadTool<'a> {
    name: &'a str,
    function: &'a str,
    diameter: &'a str,
    hits: &'a [Pt],
}

/// KiCad 9 风格的十进制 Excellon（合成）：metric_line 为 false 时不写 METRIC 行，单位只来自 ;FORMAT 注释
fn kicad_drill(file_function: &str, metric_line: bool, tools: &[KicadTool]) -> Vec<u8> {
    let mut lines = owned(&[
        "M48",
        "; DRILL file {KiCad 9.0.0} date 2000-01-01T00:00:00+00:00",
        ";FORMAT={-:-/ absolute / metric / decimal}",
        "; #@! TF.CreationDate,2000-01-01T00:00:00+00:00",
        "; #@! TF.GenerationSoftware,KiCad,Pcbnew,9.0.0",
    ]);
    lines.push(format!("; #@! TF.FileFunction,{file_function}"));
    lines.push("FMAT,2".to_owned());
    if metric_line {
        lines.push("METRIC".to_owned());
    }
    for tool in tools {
        lines.push(format!("; #@! TA.AperFunction,{}", tool.function));
        lines.push(format!("{}C{}", tool.name, tool.diameter));
    }
    lines.extend(owned(&["%", "G90", "G05"]));
    for tool in tools {
        lines.push(tool.name.to_owned());
        lines.extend(drill_hits(tool.hits, decimal));
    }
    lines.push("M30".to_owned());
    text_lines(lines)
}

fn excellon_set() -> SetFiles {
    BTreeMap::from([
        (
            "metric-tz-header.drl".to_owned(),
            (
                metric_tz_header(),
                "string template: M48 with METRIC,TZ,000.000, tool table, G05 drill hits".to_owned(),
            ),
        ),
        (
            "inch-lz-header.drl".to_owned(),
            (
                inch_lz_header(),
                "string template: M48 with INCH,LZ,00.0000, tool table, G05 drill hits".to_owned(),
            ),
        ),
        (
            "kicad-style-x2comment.drl".to_owned(),
            (
                kicad_drill(
                    "Plated,1,2,PTH",
                    false,
                    &[
                        KicadTool {
                            name: "T1",
                            function: "Plated,PTH,ViaDrill",
                            diameter: "0.400",
                            hits: &[um(12_500, -20_000), um(17_500, -20_000)],
                        },
                        KicadTool {
                            name: "T2",
                            function: "Plated,PTH,ComponentDrill",
                            diameter: "1.000",
                            hits: &[um(25_000, -30_000), um(27_540, -30_000)],
                        },
                    ],
                ),
                "string template: KiCad-style decimal drill with ;FORMAT={-:-/ absolute / metric / decimal} and XNC TF.FileFunction Plated,1,2,PTH; no METRIC line, the unit comes from the FORMAT comment".to_owned(),
            ),
        ),
        (
            "slots-g85.drl".to_owned(),
            (
                slots_g85(),
                "string template: METRIC decimal drill with hits and G85 slots".to_owned(),
            ),
        ),
    ])
}

fn metric_tz_header() -> Vec<u8> {
    let tz = |nm| digits(nm, MM_NM, 3, 3, Zeros::Tz);
    let mut lines = owned(&[
        "M48",
        "METRIC,TZ,000.000",
        "T01C0.800",
        "T02C1.000",
        "T03C3.200",
        "%",
        "G90",
        "G05",
        "T01",
    ]);
    lines.extend(drill_hits(&[um(10_000, 10_000), um(12_540, 10_000)], tz));
    lines.push("T02".to_owned());
    lines.extend(drill_hits(&[um(20_000, 15_000), um(22_540, 15_000)], tz));
    lines.push("T03".to_owned());
    lines.extend(drill_hits(&[um(5_000, 5_000)], tz));
    lines.push("M30".to_owned());
    text_lines(lines)
}

fn inch_lz_header() -> Vec<u8> {
    let lz = |nm| digits(nm, INCH_NM, 2, 4, Zeros::Lz);
    let mut lines = owned(&[
        "M48",
        "INCH,LZ,00.0000",
        "T01C0.0320",
        "T02C0.0400",
        "%",
        "G90",
        "G05",
        "T01",
    ]);
    lines.extend(drill_hits(&[mil(500, 500), mil(750, 500)], lz));
    lines.push("T02".to_owned());
    lines.extend(drill_hits(&[mil(1_000, 1_000), mil(1_250, 1_000)], lz));
    lines.push("M30".to_owned());
    text_lines(lines)
}

fn slots_g85() -> Vec<u8> {
    let slot = |from: Pt, to: Pt| {
        format!(
            "X{}Y{}G85X{}Y{}",
            decimal(from.0),
            decimal(from.1),
            decimal(to.0),
            decimal(to.1)
        )
    };
    let mut lines = owned(&[
        "M48",
        "METRIC",
        "T01C0.800",
        "T02C1.000",
        "%",
        "G90",
        "G05",
        "T01",
    ]);
    lines.extend(drill_hits(&[um(5_000, 5_000), um(10_000, 5_000)], decimal));
    lines.push("T02".to_owned());
    lines.extend(drill_hits(&[um(25_000, 5_000)], decimal));
    lines.push(slot(um(15_000, 5_000), um(20_000, 5_000)));
    lines.push(slot(um(15_000, 10_000), um(15_000, 15_000)));
    lines.push("M30".to_owned());
    text_lines(lines)
}

// ---------------------------------------------------------------------------------------------
// fixtures/generated/packages
// ---------------------------------------------------------------------------------------------

fn packages_set() -> SetFiles {
    let mut set = SetFiles::new();
    for (style, files) in [
        ("kicad-style", kicad_style()),
        ("altium-style", altium_style()),
        ("eagle-style", eagle_style()),
    ] {
        let contents: BTreeMap<&str, &[u8]> = files
            .iter()
            .map(|(name, (bytes, _))| (name.as_str(), bytes.as_slice()))
            .collect();
        set.insert(
            format!("{style}.zip"),
            (
                zip_dir(&contents),
                format!("zip of {style}/: entries sorted by name, Deflated, 1980-01-01 timestamps, mode 0644, made by Unix"),
            ),
        );
        for (name, entry) in files {
            set.insert(format!("{style}/{name}"), entry);
        }
    }
    set
}

/// 条目名即文件名、按名称字节序（BTreeMap 顺序）、Deflated、时间戳 1980-01-01 00:00:00、权限 0o644；
/// System::Unix 必须显式设置，否则 Windows 上写成 System::Dos，version made by 与外部属性随平台变化
fn zip_dir(files: &BTreeMap<&str, &[u8]>) -> Vec<u8> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644)
        .system(System::Unix);
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zip.start_file(*name, options).expect("start zip entry");
        zip.write_all(bytes).expect("write zip entry");
    }
    zip.finish().expect("finish zip").into_inner()
}

// kicad-style：板框 (100, -130)–(200, -50) mm；J1 为 4 针排针，R1 为两个贴片焊盘
const KICAD_J1: [Pt; 4] = [
    um(110_000, -60_000),
    um(110_000, -62_540),
    um(110_000, -65_080),
    um(110_000, -67_620),
];
const KICAD_R1: [Pt; 2] = [um(139_100, -80_000), um(140_900, -80_000)];
const KICAD_VIAS: [Pt; 2] = [um(130_000, -100_000), um(160_000, -100_000)];
const KICAD_MOUNTING: [Pt; 4] = [
    um(104_000, -126_000),
    um(196_000, -126_000),
    um(196_000, -54_000),
    um(104_000, -54_000),
];
const KICAD_OUTLINE: [Pt; 5] = [
    um(100_000, -130_000),
    um(200_000, -130_000),
    um(200_000, -50_000),
    um(100_000, -50_000),
    um(100_000, -130_000),
];

fn kicad_style() -> SetFiles {
    let gerber = |what: &str| format!("KiCad 9 style synthetic Gerber X2, {what}; {F64_NOTE}");
    BTreeMap::from([
        (
            "board-F_Cu.gbr".to_owned(),
            (kicad_f_cu(), gerber("Copper,L1,Top with pads, vias, tracks, an arc and a region")),
        ),
        (
            "board-B_Cu.gbr".to_owned(),
            (kicad_b_cu(), gerber("Copper,L2,Bot")),
        ),
        (
            "board-F_Mask.gbr".to_owned(),
            (kicad_mask(Position::Top), gerber("Soldermask,Top, Negative")),
        ),
        (
            "board-B_Mask.gbr".to_owned(),
            (kicad_mask(Position::Bottom), gerber("Soldermask,Bot, Negative")),
        ),
        (
            "board-F_Silkscreen.gbr".to_owned(),
            (kicad_silkscreen(), gerber("Legend,Top")),
        ),
        (
            "board-Edge_Cuts.gbr".to_owned(),
            (kicad_edge_cuts(), gerber("Profile,NP: closed 100 x 80 mm rectangle")),
        ),
        (
            "board-PTH.drl".to_owned(),
            (
                kicad_drill(
                    "Plated,1,2,PTH",
                    true,
                    &[
                        KicadTool {
                            name: "T01",
                            function: "Plated,PTH,ViaDrill",
                            diameter: "0.400",
                            hits: &KICAD_VIAS,
                        },
                        KicadTool {
                            name: "T02",
                            function: "Plated,PTH,ComponentDrill",
                            diameter: "1.000",
                            hits: &KICAD_J1,
                        },
                    ],
                ),
                "string template: KiCad 9 style synthetic plated drill, tool T01 for vias".to_owned(),
            ),
        ),
        (
            "board-NPTH.drl".to_owned(),
            (
                kicad_drill(
                    "NonPlated,1,2,NPTH",
                    true,
                    &[KicadTool {
                        name: "T01",
                        function: "NonPlated,NPTH,ComponentDrill",
                        diameter: "3.200",
                        hits: &KICAD_MOUNTING,
                    }],
                ),
                "string template: KiCad 9 style synthetic non-plated drill".to_owned(),
            ),
        ),
        (
            "board-job.gbrjob".to_owned(),
            (
                KICAD_JOB.as_bytes().to_vec(),
                "string template: KiCad 9 style synthetic JSON job, lists the 6 Gerber files only, no Finish".to_owned(),
            ),
        ),
    ])
}

/// KiCad 9 风格的 Gerber 文件头（合成；不写 TF.ProjectId，日期冻结）
fn kicad_gerber(function: FileFunction, polarity: FilePolarity) -> Gerber {
    let mut g = Gerber::new(Unit::Millimeters, 4, 6);
    g.tf(FileAttribute::GenerationSoftware(GenerationSoftware::new(
        "KiCad",
        "Pcbnew",
        Some("9.0.0"),
    )))
    .tf(FileAttribute::CreationDate(frozen_date()))
    .tf(FileAttribute::SameCoordinates(Some(Ident::Name(
        "Original".to_owned(),
    ))))
    .tf(FileAttribute::FileFunction(function))
    .tf(FileAttribute::FilePolarity(polarity))
    .fs()
    .comment("Gerber Fmt 4.6, Leading zero omitted, Abs format (unit mm)")
    .comment("Created by KiCad (PCBNEW 9.0.0) date 2000-01-01 00:00:00")
    .mo()
    .lp(Polarity::Dark)
    .linear();
    g
}

/// KiCad 风格的 aperture 表：D 码从 10 依次编号，有功能属性时 AD 前写 TA、AD 后写 TD
fn kicad_apertures(g: &mut Gerber, apertures: Vec<(Option<ApertureFunction>, Aperture)>) {
    g.comment("APERTURE LIST");
    for (code, (function, aperture)) in (10..).zip(apertures) {
        match function {
            Some(function) => g.ta(function).ad(code, aperture).td(),
            None => g.ad(code, aperture),
        };
    }
    g.comment("APERTURE END LIST");
}

fn kicad_f_cu() -> Vec<u8> {
    let mut g = kicad_gerber(copper(1, ExtendedPosition::Top), FilePolarity::Positive);
    kicad_apertures(
        &mut g,
        vec![
            (Some(ApertureFunction::ComponentPad), rect("1.7", "1.7")),
            (Some(ApertureFunction::ComponentPad), circle("1.7")),
            (
                Some(ApertureFunction::SmdPad(SmdPadType::CopperDefined)),
                rect("1", "1.4"),
            ),
            (Some(ApertureFunction::ViaPad), circle("0.8")),
            (Some(ApertureFunction::Conductor), circle("0.25")),
        ],
    );
    g.net("SIG1")
        .aperture(10)
        .flash(KICAD_J1[0])
        .aperture(12)
        .flash(KICAD_R1[0])
        .aperture(14)
        .path(&[KICAD_J1[0], um(139_100, -60_000), KICAD_R1[0]])
        .td();
    g.net("SIG2")
        .aperture(11)
        .flash(KICAD_J1[1])
        .aperture(12)
        .flash(KICAD_R1[1])
        .aperture(13)
        .flashes(&KICAD_VIAS)
        .aperture(14)
        .path(&[KICAD_R1[1], um(160_000, -80_000), KICAD_VIAS[1]])
        .path(&[
            KICAD_J1[1],
            um(125_000, -62_540),
            um(130_000, -67_540),
            KICAD_VIAS[0],
        ])
        .td();
    g.net("GND")
        .aperture(11)
        .flash(KICAD_J1[2])
        .region(&[
            um(170_000, -122_000),
            um(190_000, -122_000),
            um(190_000, -105_000),
            um(170_000, -105_000),
            um(170_000, -122_000),
        ])
        .td();
    g.net("SIG3").aperture(11).flash(KICAD_J1[3]).td();
    g.net("SIG4")
        .aperture(14)
        .multi_quadrant()
        .move_to(um(170_000, -60_000))
        .arc_to(
            InterpolationMode::ClockwiseCircular,
            um(180_000, -70_000),
            um(0, -10_000),
        )
        .line_to(um(180_000, -90_000))
        .td();
    g.finish()
}

fn kicad_b_cu() -> Vec<u8> {
    let mut g = kicad_gerber(copper(2, ExtendedPosition::Bottom), FilePolarity::Positive);
    kicad_apertures(
        &mut g,
        vec![
            (Some(ApertureFunction::ComponentPad), rect("1.7", "1.7")),
            (Some(ApertureFunction::ComponentPad), circle("1.7")),
            (Some(ApertureFunction::ViaPad), circle("0.8")),
            (Some(ApertureFunction::Conductor), circle("0.25")),
        ],
    );
    g.net("SIG1").aperture(10).flash(KICAD_J1[0]).td();
    g.net("SIG2")
        .aperture(11)
        .flash(KICAD_J1[1])
        .aperture(12)
        .flashes(&KICAD_VIAS)
        .aperture(13)
        .path(&KICAD_VIAS)
        .td();
    g.net("GND").aperture(11).flash(KICAD_J1[2]).td();
    g.net("SIG3")
        .aperture(11)
        .flash(KICAD_J1[3])
        .aperture(13)
        .path(&[KICAD_J1[3], um(118_000, -67_620), um(118_000, -110_000)])
        .td();
    g.finish()
}

/// 阻焊开窗与焊盘同尺寸（KiCad 9 默认开窗外扩为 0），过孔盖油；只有顶层有 R1
fn kicad_mask(pos: Position) -> Vec<u8> {
    let mut g = kicad_gerber(
        FileFunction::SolderMask { pos, index: None },
        FilePolarity::Negative,
    );
    let mut apertures = vec![(None, rect("1.7", "1.7")), (None, circle("1.7"))];
    if pos == Position::Top {
        apertures.push((None, rect("1", "1.4")));
    }
    kicad_apertures(&mut g, apertures);
    g.aperture(10).flash(KICAD_J1[0]);
    g.aperture(11).flashes(&KICAD_J1[1..]);
    if pos == Position::Top {
        g.aperture(12).flashes(&KICAD_R1);
    }
    g.finish()
}

fn kicad_silkscreen() -> Vec<u8> {
    let mut g = kicad_gerber(
        FileFunction::Legend {
            pos: Position::Top,
            index: None,
        },
        FilePolarity::Positive,
    );
    kicad_apertures(&mut g, vec![(None, circle("0.12"))]);
    g.aperture(10)
        .path(&[
            um(108_730, -58_730),
            um(111_270, -58_730),
            um(111_270, -68_890),
            um(108_730, -68_890),
            um(108_730, -58_730),
        ])
        .path(&[um(138_300, -78_900), um(141_700, -78_900)])
        .path(&[um(138_300, -81_100), um(141_700, -81_100)])
        .finish()
}

fn kicad_edge_cuts() -> Vec<u8> {
    let mut g = kicad_gerber(
        FileFunction::Profile(Some(Profile::NonPlated)),
        FilePolarity::Positive,
    );
    kicad_apertures(
        &mut g,
        vec![(Some(ApertureFunction::Profile), circle("0.1"))],
    );
    g.aperture(10).path(&KICAD_OUTLINE).finish()
}

/// KiCad 9 风格的 JSON job：首个键为 Header；只列 6 个 Gerber 文件，不列钻孔；不写 Finish
const KICAD_JOB: &str = r#"{
  "Header": {
    "GenerationSoftware": {
      "Vendor": "KiCad",
      "Application": "Pcbnew",
      "Version": "9.0.0"
    },
    "CreationDate": "2000-01-01T00:00:00+00:00"
  },
  "GeneralSpecs": {
    "Size": {
      "X": 100.0,
      "Y": 80.0
    },
    "LayerNumber": 2,
    "BoardThickness": 1.6
  },
  "FilesAttributes": [
    {
      "Path": "board-F_Cu.gbr",
      "FileFunction": "Copper,L1,Top",
      "FilePolarity": "Positive"
    },
    {
      "Path": "board-B_Cu.gbr",
      "FileFunction": "Copper,L2,Bot",
      "FilePolarity": "Positive"
    },
    {
      "Path": "board-F_Mask.gbr",
      "FileFunction": "Soldermask,Top",
      "FilePolarity": "Negative"
    },
    {
      "Path": "board-B_Mask.gbr",
      "FileFunction": "Soldermask,Bot",
      "FilePolarity": "Negative"
    },
    {
      "Path": "board-F_Silkscreen.gbr",
      "FileFunction": "Legend,Top",
      "FilePolarity": "Positive"
    },
    {
      "Path": "board-Edge_Cuts.gbr",
      "FileFunction": "Profile,NP",
      "FilePolarity": "Positive"
    }
  ],
  "MaterialStackup": [
    {
      "Type": "SolderMask",
      "Thickness": 0.01,
      "Name": "Top Solder Mask"
    },
    {
      "Type": "Copper",
      "Thickness": 0.035,
      "Name": "F.Cu"
    },
    {
      "Type": "Dielectric",
      "Thickness": 1.51,
      "Material": "FR4",
      "Name": "F.Cu/B.Cu"
    },
    {
      "Type": "Copper",
      "Thickness": 0.035,
      "Name": "B.Cu"
    },
    {
      "Type": "SolderMask",
      "Thickness": 0.01,
      "Name": "Bottom Solder Mask"
    }
  ]
}
"#;

// altium-style：板框 (0, 0)–(60, 40) mm；X1（无 X2 属性），FS 4.4，冗余 G71
const ALTIUM_PINS: [Pt; 3] = [um(5_000, 5_000), um(7_540, 5_000), um(10_080, 5_000)];
const ALTIUM_SMD: [Pt; 2] = [um(20_000, 20_000), um(21_800, 20_000)];
const ALTIUM_VIAS: [Pt; 2] = [um(30_000, 10_000), um(40_000, 30_000)];
const ALTIUM_MOUNTING: [Pt; 2] = [um(55_000, 35_000), um(55_000, 5_000)];

fn altium_style() -> SetFiles {
    let gerber = |what: &str| {
        format!("Altium style synthetic Gerber X1 without attributes, {what}; {F64_NOTE}")
    };
    BTreeMap::from([
        ("board.GTL".to_owned(), (altium_gtl(), gerber("top copper"))),
        ("board.GBL".to_owned(), (altium_gbl(), gerber("bottom copper"))),
        ("board.GTS".to_owned(), (altium_mask(true), gerber("top solder mask openings"))),
        ("board.GBS".to_owned(), (altium_mask(false), gerber("bottom solder mask openings"))),
        ("board.GTO".to_owned(), (altium_gto(), gerber("top overlay"))),
        ("board.GKO".to_owned(), (altium_gko(), gerber("keep-out layer used as the board outline"))),
        (
            "board.TXT".to_owned(),
            (
                altium_txt(),
                "string template: Altium style synthetic NC drill with METRIC,LZ, ;FILE_FORMAT=4:4 and ;TYPE=PLATED / ;TYPE=NON_PLATED sections".to_owned(),
            ),
        ),
        (
            "board.REP".to_owned(),
            (
                ALTIUM_REPORT.as_bytes().to_vec(),
                "string template: Altium style synthetic plain-text report, not a manufacturing file".to_owned(),
            ),
        ),
    ])
}

/// Altium 风格的 Gerber 文件头：只有 G04 注释，不写任何 X2 属性
fn altium_gerber(layer: &str, physical_order: Option<u32>, color: u32) -> Gerber {
    let mut g = Gerber::new(Unit::Millimeters, 4, 4);
    g.comment(&format!("Altium style synthetic export: {layer}"));
    if let Some(order) = physical_order {
        g.comment(&format!("Layer_Physical_Order={order}"));
    }
    g.comment(&format!("Layer_Color={color}"))
        .fs()
        .mo()
        .cmd(GCode::Unit(Unit::Millimeters))
        .linear();
    g
}

fn altium_gtl() -> Vec<u8> {
    let mut g = altium_gerber("Top Layer", Some(1), 255);
    g.ad(10, rect("1.524", "1.524"))
        .ad(11, circle("1.524"))
        .ad(12, rect("0.9", "1"))
        .ad(13, circle("0.6"))
        .ad(14, circle("0.254"))
        .aperture(10)
        .flash(ALTIUM_PINS[0])
        .aperture(11)
        .flashes(&ALTIUM_PINS[1..])
        .aperture(12)
        .flashes(&ALTIUM_SMD)
        .aperture(13)
        .flashes(&ALTIUM_VIAS)
        .aperture(14)
        .path(&[
            ALTIUM_PINS[0],
            um(5_000, 12_000),
            um(20_000, 12_000),
            ALTIUM_SMD[0],
        ])
        .path(&[ALTIUM_SMD[1], um(30_000, 20_000), ALTIUM_VIAS[0]])
        .finish()
}

fn altium_gbl() -> Vec<u8> {
    let mut g = altium_gerber("Bottom Layer", Some(2), 16_711_680);
    g.ad(10, rect("1.524", "1.524"))
        .ad(11, circle("1.524"))
        .ad(12, circle("0.6"))
        .ad(13, circle("0.254"))
        .aperture(10)
        .flash(ALTIUM_PINS[0])
        .aperture(11)
        .flashes(&ALTIUM_PINS[1..])
        .aperture(12)
        .flashes(&ALTIUM_VIAS)
        .aperture(13)
        .path(&[ALTIUM_VIAS[0], um(40_000, 10_000), ALTIUM_VIAS[1]])
        .finish()
}

/// 阻焊开窗比焊盘大 0.1 mm，过孔盖油；只有顶层有贴片焊盘
fn altium_mask(top: bool) -> Vec<u8> {
    let (layer, color) = if top {
        ("Top Solder", 8_388_736)
    } else {
        ("Bottom Solder", 16_711_935)
    };
    let mut g = altium_gerber(layer, None, color);
    g.ad(10, rect("1.624", "1.624")).ad(11, circle("1.624"));
    if top {
        g.ad(12, rect("1", "1.1"));
    }
    g.aperture(10)
        .flash(ALTIUM_PINS[0])
        .aperture(11)
        .flashes(&ALTIUM_PINS[1..]);
    if top {
        g.aperture(12).flashes(&ALTIUM_SMD);
    }
    g.finish()
}

fn altium_gto() -> Vec<u8> {
    let mut g = altium_gerber("Top Overlay", None, 65_535);
    g.ad(10, circle("0.2"))
        .aperture(10)
        .path(&[
            um(3_500, 3_500),
            um(11_600, 3_500),
            um(11_600, 6_500),
            um(3_500, 6_500),
            um(3_500, 3_500),
        ])
        .finish()
}

fn altium_gko() -> Vec<u8> {
    let mut g = altium_gerber("Keep-Out Layer", None, 16_711_935);
    g.ad(10, circle("0.1"))
        .aperture(10)
        .path(&[
            um(0, 0),
            um(60_000, 0),
            um(60_000, 40_000),
            um(0, 40_000),
            um(0, 0),
        ])
        .finish()
}

fn altium_txt() -> Vec<u8> {
    let lz = |nm| digits(nm, MM_NM, 4, 4, Zeros::Lz);
    let mut lines = owned(&[
        "M48",
        ";Layer_Color=9474304",
        ";FILE_FORMAT=4:4",
        "METRIC,LZ",
        ";TYPE=PLATED",
        "T1F00S00C1.0000",
        "T2F00S00C0.3000",
        ";TYPE=NON_PLATED",
        "T3F00S00C3.0000",
        "%",
        "T01",
    ]);
    lines.extend(drill_hits(&ALTIUM_PINS, lz));
    lines.push("T02".to_owned());
    lines.extend(drill_hits(&ALTIUM_VIAS, lz));
    lines.push("T03".to_owned());
    lines.extend(drill_hits(&ALTIUM_MOUNTING, lz));
    lines.push("M30".to_owned());
    text_lines(lines)
}

/// 纯文本报告：不含任何嗅探标记（无 %、无 G04 / M48 开头的行、无 T<数字> 或 X/Y<数字> 开头的行）
const ALTIUM_REPORT: &str = "Synthetic report in the style of an Altium CAM output summary.
This is not a manufacturing file.

Output files:
  board.GTL  top copper
  board.GBL  bottom copper
  board.GTS  top solder mask
  board.GBS  bottom solder mask
  board.GTO  top overlay
  board.GKO  keep-out layer (board outline)
  board.TXT  NC drill, plated and non-plated sections

Units: millimetres
Gerber number format: 4.4, leading zeros omitted, absolute
Drill number format: 4.4, leading zeros kept
Drill hits: 7
";

// eagle-style：板 (0, 0)–(40, 30) mm，没有板框层；X1（RS-274X）+ EAGLE 9 的 G04 #@! %TF.Part 注释
const EAGLE_PINS: [Pt; 3] = [um(10_000, 10_000), um(12_540, 10_000), um(15_080, 10_000)];
const EAGLE_SMD: [Pt; 2] = [um(25_000, 15_000), um(27_000, 15_000)];
const EAGLE_VIA: Pt = um(35_000, 15_000);

fn eagle_style() -> SetFiles {
    let gerber = |what: &str| format!("EAGLE 9 style synthetic RS-274X, {what}; {F64_NOTE}");
    BTreeMap::from([
        ("board.cmp".to_owned(), (eagle_cmp(), gerber("top copper"))),
        ("board.sol".to_owned(), (eagle_sol(), gerber("bottom copper"))),
        ("board.stc".to_owned(), (eagle_mask(true), gerber("top stop mask"))),
        ("board.sts".to_owned(), (eagle_mask(false), gerber("bottom stop mask"))),
        (
            "board.drd".to_owned(),
            (
                eagle_drd(),
                "string template: EAGLE style synthetic Excellon with METRIC,TZ,000.000 and a ;GenerationSoftware header comment".to_owned(),
            ),
        ),
        (
            "board.gbrjob".to_owned(),
            (
                EAGLE_JOB.as_bytes().to_vec(),
                "string template: EAGLE style synthetic job in Gerber syntax, layer count only, no board size".to_owned(),
            ),
        ),
    ])
}

/// EAGLE 的八边形焊盘宏 OC8（大写 X 乘号是 EAGLE 输出的原样写法）
fn oc8_macro() -> ApertureMacro {
    ApertureMacro::new("OC8").add_content(
        PolygonPrimitive::new(MacroInteger::Value(8))
            .with_diameter(MacroDecimal::Expression("1.08239X$1".to_owned()))
            .with_angle(MacroDecimal::Value(dec("22.5"))),
    )
}

/// EAGLE 9 风格的文件头：G75、MO 在 FS 之前、IN / IPPOS（已弃用的默认值）、OC8 宏
fn eagle_gerber(image_name: &str) -> Gerber {
    let mut g = Gerber::new(Unit::Millimeters, 3, 4);
    g.comment("EAGLE Gerber RS-274X export")
        .comment("#@! %TF.Part,Single")
        .multi_quadrant()
        .mo()
        .fs()
        .lp(Polarity::Dark)
        .cmd(ExtendedCode::ImageName(ImageName {
            name: image_name.to_owned(),
        }))
        .cmd(ExtendedCode::ImagePolarity(ImagePolarity::Positive))
        .cmd(oc8_macro())
        .linear();
    g
}

fn eagle_cmp() -> Vec<u8> {
    let mut g = eagle_gerber("Top Copper");
    g.ad(10, macro_aperture("OC8", &["1.6"]))
        .ad(11, rect("1.2", "1"))
        .ad(12, circle("0.6"))
        .ad(13, circle("0.254"))
        .aperture(10)
        .flashes(&EAGLE_PINS)
        .aperture(11)
        .flashes(&EAGLE_SMD)
        .aperture(12)
        .flash(EAGLE_VIA)
        .aperture(13)
        .path(&[
            EAGLE_PINS[0],
            um(10_000, 20_000),
            um(25_000, 20_000),
            EAGLE_SMD[0],
        ])
        .path(&[EAGLE_SMD[1], EAGLE_VIA])
        .finish()
}

fn eagle_sol() -> Vec<u8> {
    let mut g = eagle_gerber("Bottom Copper");
    g.ad(10, macro_aperture("OC8", &["1.6"]))
        .ad(11, circle("0.6"))
        .ad(12, circle("0.254"))
        .aperture(10)
        .flashes(&EAGLE_PINS)
        .aperture(11)
        .flash(EAGLE_VIA)
        .aperture(12)
        .path(&[
            EAGLE_VIA,
            um(35_000, 25_000),
            um(12_540, 25_000),
            EAGLE_PINS[1],
        ])
        .finish()
}

/// 阻焊开窗：排针 OC8 1.8，顶层另有贴片开窗
fn eagle_mask(top: bool) -> Vec<u8> {
    let mut g = eagle_gerber(if top {
        "Soldermask Top"
    } else {
        "Soldermask Bottom"
    });
    g.ad(10, macro_aperture("OC8", &["1.8"]));
    if top {
        g.ad(11, rect("1.3", "1.1"));
    }
    g.aperture(10).flashes(&EAGLE_PINS);
    if top {
        g.aperture(11).flashes(&EAGLE_SMD);
    }
    g.finish()
}

fn eagle_drd() -> Vec<u8> {
    let tz = |nm| digits(nm, MM_NM, 3, 3, Zeros::Tz);
    let mut lines = owned(&[
        "M48",
        ";GenerationSoftware,Autodesk,EAGLE,9.6.2*%",
        "FMAT,2",
        "METRIC,TZ,000.000",
        "T1C1.000",
        "T2C0.350",
        "%",
        "G90",
        "T1",
    ]);
    lines.extend(drill_hits(&EAGLE_PINS, tz));
    lines.push("T2".to_owned());
    lines.extend(drill_hits(&[EAGLE_VIA], tz));
    lines.push("M30".to_owned());
    text_lines(lines)
}

/// EAGLE 风格的 Gerber 语法 job：只有层数，没有板尺寸，不含所有者属性
const EAGLE_JOB: &str = "G04 EAGLE Gerber job file, synthetic*
%TF.GenerationSoftware,Autodesk,EAGLE,9.6.2*%
%TF.CreationDate,2000-01-01T00:00:00+00:00*%
%TF.FileFunction,JobInfo*%
%TF.Part,Single*%
%TJ.B_LayerNum,2*%
M02*
";

// ---------------------------------------------------------------------------------------------
// 磁盘比较与 BLESS
// ---------------------------------------------------------------------------------------------

/// 仓库 fixtures/ 的绝对路径（CARGO_MANIFEST_DIR 为 <仓库>/crates/copperlens）
fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("repository root")
        .join("fixtures")
}

/// set 目录下的全部文件：相对 fixtures/ 的路径（/ 分隔）→ 内容；目录不存在时为空
fn files_on_disk(root: &Path, set: &str) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut dirs = vec![root.join(set)];
    while let Some(dir) = dirs.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => panic!("read {}: {e}", dir.display()),
        };
        for entry in entries {
            let path = entry.expect("read fixture dir entry").path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let rel: Vec<String> = path
                .strip_prefix(root)
                .expect("entry is under fixtures/")
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            let bytes = fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
            files.insert(rel.join("/"), bytes);
        }
    }
    files
}

/// 与磁盘比较：缺失、内容不同、多余（只看本文件负责的 3 个 set）
fn drift(root: &Path, expected: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
    let on_disk: BTreeMap<String, Vec<u8>> = SETS
        .iter()
        .flat_map(|set| files_on_disk(root, set))
        .collect();
    let mut problems = Vec::new();
    for (path, bytes) in expected {
        match on_disk.get(path) {
            None => problems.push(format!("missing: fixtures/{path}")),
            Some(actual) if actual != bytes => problems.push(format!("differs: fixtures/{path}")),
            Some(_) => {}
        }
    }
    for path in on_disk.keys().filter(|p| !expected.contains_key(*p)) {
        problems.push(format!("extra: fixtures/{path}"));
    }
    problems
}

/// 删除 3 个 set 下的多余文件，写入内容有变化的文件
fn bless(root: &Path, expected: &BTreeMap<String, Vec<u8>>) {
    for set in SETS {
        for path in files_on_disk(root, set).keys() {
            if !expected.contains_key(path) {
                let stale = root.join(path);
                fs::remove_file(&stale)
                    .unwrap_or_else(|e| panic!("remove {}: {e}", stale.display()));
            }
        }
    }
    for (path, bytes) in expected {
        let target = root.join(path);
        if fs::read(&target).is_ok_and(|current| current == *bytes) {
            continue;
        }
        let parent = target.parent().expect("fixture file has a parent dir");
        fs::create_dir_all(parent).unwrap_or_else(|e| panic!("create {}: {e}", parent.display()));
        fs::write(&target, bytes).unwrap_or_else(|e| panic!("write {}: {e}", target.display()));
    }
}

/// 解析本文件生成的 `X<int>Y<int>D0<n>*` 行（两个坐标总是同时写出）；带 I/J 的圆弧行不在其中
fn operations(gerber: &str) -> Vec<(i64, i64, u8)> {
    gerber
        .lines()
        .filter_map(|line| {
            let (x, rest) = line.strip_prefix('X')?.split_once('Y')?;
            let (y, d) = rest.split_once('D')?;
            let d = d.strip_suffix('*')?;
            Some((x.parse().ok()?, y.parse().ok()?, d.parse().ok()?))
        })
        .collect()
}

fn generated_text<'a>(all: &'a BTreeMap<String, Vec<u8>>, path: &str) -> &'a str {
    let bytes = all
        .get(path)
        .unwrap_or_else(|| panic!("{path} is not generated"));
    std::str::from_utf8(bytes).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}
