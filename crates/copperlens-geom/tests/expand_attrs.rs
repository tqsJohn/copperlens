//! ItemOrigin 的属性来源：SR 副本取 body 对象的属性集（不是 SR 包装）、块 flash 内图元的外层 /
//! 内层属性集分离（嵌套块只记最外层）、对象种类 flash / draw / arc / region。

mod common;

use common::{arc, circle, expand, known, pt, Layer};
use copperlens_geom::expand::{BlockOrigin, ItemKind};
use copperlens_model::aperture::ApertureDef;
use copperlens_model::attrs::AttrSetId;
use copperlens_model::decimal::LengthUnit;
use copperlens_model::graphics::{ArcDir, DCode, GraphicsObject, GraphicsStream, ObjectKind};

const MM: i64 = 1_000_000;

/// 块 aperture code 的对象列表。
fn block_objects(stream: &mut GraphicsStream, code: u32) -> &mut Vec<GraphicsObject> {
    match &mut stream.apertures.get_mut(&DCode(code)).expect("block").def {
        ApertureDef::Block { objects } => objects,
        other => panic!("block aperture expected, got {other:?}"),
    }
}

#[test]
fn sr_copies_share_body_object_attrs() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(10, circle("0.5", None));
    layer.begin_sr(2, 2, "5", "5");
    layer.flash(10, 0, 0);
    layer.end();
    let mut stream = layer.build();
    let body = AttrSetId(1);
    match &mut stream.objects[0].kind {
        ObjectKind::StepRepeat(sr) => sr.objects[0].attrs = body,
        other => panic!("SR expected, got {other:?}"),
    }
    // SR 包装对象自身没有属性
    assert_eq!(stream.objects[0].attrs, AttrSetId::EMPTY);

    let expanded = expand(&stream);
    let items = known(&expanded);
    assert_eq!(items.len(), 4);
    let mut instances: Vec<u32> = items.iter().map(|item| item.origin.instance).collect();
    instances.sort_unstable();
    assert_eq!(instances, [0, 1, 2, 3]);
    for item in items {
        assert_eq!(item.origin.attrs, body);
        assert_ne!(item.origin.attrs, AttrSetId::EMPTY);
        assert_eq!(item.origin.kind, ItemKind::Flash);
        assert_eq!(item.origin.block, None);
        assert_eq!(item.origin.object, 0);
    }
}

#[test]
fn block_flash_splits_outer_and_inner_attrs() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(11, circle("0.3", None));
    layer.begin_block(100);
    layer.flash(11, 0, 0);
    layer.region(&[pt(0, 0), pt(MM, 0), pt(MM, MM)]);
    layer.end();
    layer.flash(100, MM, MM);
    let mut stream = layer.build();
    let (inner_flash, inner_region, outer) = (AttrSetId(1), AttrSetId(2), AttrSetId(3));
    let objects = block_objects(&mut stream, 100);
    objects[0].attrs = inner_flash;
    objects[1].attrs = inner_region;
    stream.objects[0].attrs = outer;

    let expanded = expand(&stream);
    let items = known(&expanded);
    assert_eq!(items.len(), 2);
    let flash = &items[0].origin;
    assert_eq!(flash.kind, ItemKind::Flash);
    assert_eq!(flash.aperture, Some(DCode(11)));
    assert_eq!(flash.attrs, outer);
    assert_eq!(
        flash.block,
        Some(BlockOrigin {
            aperture: DCode(100),
            inner_attrs: inner_flash,
        })
    );
    let region = &items[1].origin;
    assert_eq!(region.kind, ItemKind::Region);
    assert_eq!(region.aperture, None);
    assert_eq!(region.attrs, outer);
    assert_eq!(
        region.block,
        Some(BlockOrigin {
            aperture: DCode(100),
            inner_attrs: inner_region,
        })
    );
}

#[test]
fn nested_blocks_record_the_outermost_flash() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(11, circle("0.3", None));
    layer.begin_block(100);
    layer.flash(11, 0, 0);
    layer.end();
    layer.begin_block(101);
    layer.flash(100, 0, 0);
    layer.end();
    layer.flash(101, MM, MM);
    let mut stream = layer.build();
    let (innermost, middle, outer) = (AttrSetId(1), AttrSetId(2), AttrSetId(3));
    block_objects(&mut stream, 100)[0].attrs = innermost;
    block_objects(&mut stream, 101)[0].attrs = middle;
    stream.objects[0].attrs = outer;

    let expanded = expand(&stream);
    let items = known(&expanded);
    assert_eq!(items.len(), 1);
    let origin = &items[0].origin;
    assert_eq!(origin.kind, ItemKind::Flash);
    assert_eq!(origin.aperture, Some(DCode(11)));
    assert_eq!(origin.attrs, outer);
    assert_eq!(
        origin.block,
        Some(BlockOrigin {
            aperture: DCode(101),
            inner_attrs: innermost,
        })
    );
}

#[test]
fn top_level_kinds_and_own_attrs() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(10, circle("0.1", None));
    layer.region(&[pt(0, 0), pt(MM, 0), pt(MM, MM)]);
    layer.line(10, pt(0, 0), pt(MM, 0));
    layer.arc(10, arc(pt(MM, 0), pt(0, MM), pt(0, 0), ArcDir::Ccw));
    layer.flash(10, 0, 0);
    let mut stream = layer.build();
    for (i, object) in stream.objects.iter_mut().enumerate() {
        object.attrs = AttrSetId(u32::try_from(i).expect("small") + 1);
    }

    let expanded = expand(&stream);
    let items = known(&expanded);
    let kinds: Vec<ItemKind> = items.iter().map(|item| item.origin.kind).collect();
    assert_eq!(
        kinds,
        [
            ItemKind::Region,
            ItemKind::Draw,
            ItemKind::Arc,
            ItemKind::Flash
        ]
    );
    let names: Vec<&str> = kinds.iter().map(|kind| kind.as_str()).collect();
    assert_eq!(names, ["region", "draw", "arc", "flash"]);
    for (i, item) in items.iter().enumerate() {
        assert_eq!(item.origin.attrs, stream.objects[i].attrs);
        assert_eq!(item.origin.block, None);
    }
}
