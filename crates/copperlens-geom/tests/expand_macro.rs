//! aperture macro：精确有理除法、half-even、90° 精确旋转、Eagle OC8、绕宏原点旋转、
//! 未定义变量、moiré、thermal、表达式过深与除零。

mod common;

use common::{codes, expand, known, macro_ap, pt, Layer};
use copperlens_geom::expand::{Expanded, Exposure, Shape};
use copperlens_model::decimal::LengthUnit;
use copperlens_model::graphics::Polarity;
use copperlens_model::nm::{Nm, Point};

/// 单个宏 aperture D10 在 (x, y) 处 flash 一次。
fn flash_macro(body: &str, params: &[&str], x: i64, y: i64) -> Expanded {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.am("M", body);
    layer.ad(10, macro_ap("M", params));
    layer.flash(10, x, y);
    expand(&layer.build())
}

/// 唯一图元的 Group：(at, parts)。
fn group(expanded: &Expanded) -> (Point, Vec<(Exposure, Shape)>) {
    let items = known(expanded);
    assert_eq!(items.len(), 1);
    match &items[0].shape {
        Shape::Group { at, parts, key } => {
            assert_eq!(key.aperture.0, 10);
            (*at, parts.to_vec())
        }
        other => panic!("group expected, got {other:?}"),
    }
}

fn vertices(shape: &Shape) -> Vec<(i64, i64)> {
    match shape {
        Shape::Polygon { vertices } => vertices.iter().map(|p| (p.x.0, p.y.0)).collect(),
        other => panic!("polygon expected, got {other:?}"),
    }
}

fn sorted(mut v: Vec<(i64, i64)>) -> Vec<(i64, i64)> {
    v.sort_unstable();
    v
}

#[test]
fn macro_division_exact_rational_single_rounding() {
    let expanded = flash_macro("1,1,$1/3+$1/3+$1/3,0,0*", &["1.0"], 0, 0);
    let (_, parts) = group(&expanded);
    // 逐项舍入会得到 333_333 × 3 = 999_999
    assert_eq!(
        parts,
        [(
            Exposure::On,
            Shape::Circle {
                center: pt(0, 0),
                diameter: Nm(1_000_000)
            }
        )]
    );
}

#[test]
fn macro_tie_rounds_half_even() {
    let diameter = |param: &str| {
        let (_, parts) = group(&flash_macro("1,1,$1,0,0*", &[param], 0, 0));
        match parts[..] {
            [(Exposure::On, Shape::Circle { diameter, .. })] => diameter.0,
            _ => panic!("one circle expected: {parts:?}"),
        }
    };
    assert_eq!(diameter("0.0000025"), 2);
    assert_eq!(diameter("0.0000035"), 4);
}

#[test]
fn macro_rotation_90_exact() {
    let (_, parts) = group(&flash_macro("21,1,2.0,1.0,1,0,90*", &[], 0, 0));
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].0, Exposure::On);
    assert_eq!(
        sorted(vertices(&parts[0].1)),
        [
            (-500_000, 0),
            (-500_000, 2_000_000),
            (500_000, 0),
            (500_000, 2_000_000)
        ]
    );
}

#[test]
fn macro_rotation_22_5_eagle_oc8() {
    // %AMOC8*5,1,8,0,0,1.08239X$1,22.5*%
    let (_, parts) = group(&flash_macro("5,1,8,0,0,1.08239X$1,22.5*", &["1.0"], 0, 0));
    assert_eq!(parts.len(), 1);
    let v = vertices(&parts[0].1);
    assert_eq!(v.len(), 8);
    assert_eq!(v[0], (499_999, 207_106));
    assert_eq!(v[2], (-207_106, 499_999));
    // 正八边形关于原点对称
    for i in 0..4 {
        assert_eq!(v[i + 4], (-v[i].0, -v[i].1), "vertex {i}");
    }
}

#[test]
fn macro_rotates_about_macro_origin() {
    // 中心 (1, 0) mm 的原语 21 旋转 90° 后中心落在 (0, 1) mm，而不是原地转
    let (at, parts) = group(&flash_macro(
        "21,1,2.0,1.0,1,0,90*",
        &[],
        5_000_000,
        5_000_000,
    ));
    assert_eq!(at, pt(5_000_000, 5_000_000));
    let v = vertices(&parts[0].1);
    let cx = v.iter().map(|p| p.0).sum::<i64>() / 4;
    let cy = v.iter().map(|p| p.1).sum::<i64>() / 4;
    assert_eq!((cx, cy), (0, 1_000_000));
    // 圆原语的可选旋转同样绕宏原点
    let (_, parts) = group(&flash_macro("1,1,0.5,2,0,90*", &[], 0, 0));
    assert_eq!(
        parts,
        [(
            Exposure::On,
            Shape::Circle {
                center: pt(0, 2_000_000),
                diameter: Nm(500_000)
            }
        )]
    );
}

#[test]
fn macro_undefined_var_is_zero_warning() {
    let expanded = flash_macro("1,1,1.0,$5,0*", &["0.5"], 0, 0);
    let (_, parts) = group(&expanded);
    assert_eq!(
        parts,
        [(
            Exposure::On,
            Shape::Circle {
                center: pt(0, 0),
                diameter: Nm(1_000_000)
            }
        )]
    );
    assert_eq!(codes(&expanded), ["geom_macro_undefined_var"]);
    // warning 不阻断
    assert!(expanded.diagnostics[0].affected_outputs.is_empty());
}

#[test]
fn macro_moire_unsupported() {
    let expanded = flash_macro("6,0,0,1.0,0.1,0.1,2,0.01,1.2,0*", &[], 0, 0);
    assert!(expanded.items.is_blocked());
    assert_eq!(codes(&expanded), ["geom_unsupported_primitive"]);
    let diag = &expanded.diagnostics[0];
    assert_eq!(diag.affected_outputs, ["layer:test.gbr/items"]);
    // span：AD 定义在前，出错的宏语句在后
    assert_eq!(diag.spans.len(), 2);
}

#[test]
fn thermal_is_group_on_off() {
    let (_, parts) = group(&flash_macro("7,0,0,1.0,0.6,0.2,0*", &[], 0, 0));
    let exposures: Vec<Exposure> = parts.iter().map(|(e, _)| *e).collect();
    assert_eq!(
        exposures,
        [Exposure::On, Exposure::Off, Exposure::Off, Exposure::Off]
    );
    assert_eq!(
        parts[0].1,
        Shape::Circle {
            center: pt(0, 0),
            diameter: Nm(1_000_000)
        }
    );
    assert_eq!(
        parts[1].1,
        Shape::Circle {
            center: pt(0, 0),
            diameter: Nm(600_000)
        }
    );
    // 两条缝贯穿外圆：水平 1.0 × 0.2、竖直 0.2 × 1.0
    assert_eq!(
        sorted(vertices(&parts[2].1)),
        [
            (-500_000, -100_000),
            (-500_000, 100_000),
            (500_000, -100_000),
            (500_000, 100_000)
        ]
    );
    assert_eq!(
        sorted(vertices(&parts[3].1)),
        [
            (-100_000, -500_000),
            (-100_000, 500_000),
            (100_000, -500_000),
            (100_000, 500_000)
        ]
    );
    // 排在 On 原语之后的 thermal 移到最前，不会挖去前面的图形
    let (_, parts) = group(&flash_macro("1,1,0.3,0,0*7,0,0,1.0,0.6,0.2,0*", &[], 0, 0));
    assert_eq!(parts.len(), 5);
    assert_eq!(parts[4].0, Exposure::On);
    // 排在 Off 原语之后的 thermal 无法表示
    let expanded = flash_macro("1,1,0.3,0,0*1,0,0.1,0,0*7,0,0,1.0,0.6,0.2,0*", &[], 0, 0);
    assert_eq!(codes(&expanded), ["geom_unsupported_primitive"]);
}

#[test]
fn macro_kicad_roundrect_comments_and_sums() {
    // KiCad 6+ RoundRect：0 注释原语、$1+$1、轮廓与矢量线
    let body = "0 Rectangle with rounded corners*\
        0 $1 Rounding radius*\
        4,1,4,$2,$3,$4,$5,$6,$7,$8,$9,$2,$3,0*\
        1,1,$1+$1,$2,$3*\
        20,1,$1+$1,$2,$3,$4,$5,0*";
    let params = [
        "0.1", "-0.4", "-0.3", "0.4", "-0.3", "0.4", "0.3", "-0.4", "0.3",
    ];
    let (_, parts) = group(&flash_macro(body, &params, 0, 0));
    assert_eq!(parts.len(), 3);
    assert_eq!(
        vertices(&parts[0].1),
        [
            (-400_000, -300_000),
            (400_000, -300_000),
            (400_000, 300_000),
            (-400_000, 300_000)
        ]
    );
    assert_eq!(
        parts[1].1,
        Shape::Circle {
            center: pt(-400_000, -300_000),
            diameter: Nm(200_000)
        }
    );
    // 水平矢量线：法向精确，角点为整数
    assert_eq!(
        sorted(vertices(&parts[2].1)),
        [
            (-400_000, -400_000),
            (-400_000, -200_000),
            (400_000, -400_000),
            (400_000, -200_000)
        ]
    );
}

#[test]
fn macro_div_zero_and_depth_blocked() {
    let expanded = flash_macro("1,1,1/$1,0,0*", &["0"], 0, 0);
    assert!(expanded.items.is_blocked());
    assert_eq!(codes(&expanded), ["geom_macro_div_zero"]);

    // 圆心 x 为 65 层一元负号：最深的节点深度 66 > 64
    let deep = format!("1,1,1,{}1,0*", "-".repeat(65));
    let expanded = flash_macro(&deep, &[], 0, 0);
    assert!(expanded.items.is_blocked());
    assert_eq!(codes(&expanded), ["geom_macro_expr_too_deep"]);
    // 63 层：最深 64，正好不超；63 次取负得 −1
    let ok = format!("1,1,1,{}1,0*", "-".repeat(63));
    let (_, parts) = group(&flash_macro(&ok, &[], 0, 0));
    assert_eq!(
        parts,
        [(
            Exposure::On,
            Shape::Circle {
                center: pt(-1_000_000, 0),
                diameter: Nm(1_000_000)
            }
        )]
    );

    // 宏 flash 在 LPC 下仍是一个 Clear 的 Group
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.am("M", "1,1,1,0,0*");
    layer.ad(10, macro_ap("M", &[]));
    layer.lp(Polarity::Clear);
    layer.flash(10, 0, 0);
    let expanded = expand(&layer.build());
    assert_eq!(known(&expanded)[0].polarity, Polarity::Clear);
}
