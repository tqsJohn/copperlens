//! rstar 空间索引。所有者：TASK-016
//!
//! 静态 R 树：`RTree<GeomWithData<Rectangle<[i64; 2]>, u32>>`，只用 `bulk_load` 建树、
//! `locate_in_envelope_intersecting` 查询——二者只比较坐标。不调用 insert / nearest_neighbor
//! 等会计算面积或距离的接口：i64 坐标下那些乘法可能溢出。坐标单位由调用方决定（measure 用未缩放
//! nm），盒子是闭区间。

use copperlens_model::graphics::BBox;
use copperlens_model::nm::{Nm, Point};
use rstar::primitives::{GeomWithData, Rectangle};
use rstar::{RTree, AABB};

type Entry = GeomWithData<Rectangle<[i64; 2]>, u32>;

/// 一组包围盒的静态索引：第 i 个盒子的编号为 i。
pub struct ItemIndex {
    tree: RTree<Entry>,
}

impl ItemIndex {
    /// 按给定顺序编号建树。
    pub fn new(boxes: &[BBox]) -> ItemIndex {
        let entries = boxes
            .iter()
            .zip(0u32..)
            .map(|(b, i)| {
                GeomWithData::new(Rectangle::from_corners(corner(b.min), corner(b.max)), i)
            })
            .collect();
        ItemIndex {
            tree: RTree::bulk_load(entries),
        }
    }

    /// 与 query 相交（含边界接触）的盒子编号，升序。
    pub fn intersecting(&self, query: BBox) -> Vec<u32> {
        let envelope = AABB::from_corners(corner(query.min), corner(query.max));
        let mut hits: Vec<u32> = self
            .tree
            .locate_in_envelope_intersecting(envelope)
            .map(|entry| entry.data)
            .collect();
        hits.sort_unstable();
        hits
    }

    /// 盒子总数。
    pub fn len(&self) -> usize {
        self.tree.size()
    }

    pub fn is_empty(&self) -> bool {
        self.tree.size() == 0
    }
}

fn corner(p: Point) -> [i64; 2] {
    [p.x.0, p.y.0]
}

/// 向四周扩大 r（饱和到 i64）。
pub fn inflate(b: BBox, r: i64) -> BBox {
    let r = r.max(0);
    BBox {
        min: Point {
            x: Nm(b.min.x.0.saturating_sub(r)),
            y: Nm(b.min.y.0.saturating_sub(r)),
        },
        max: Point {
            x: Nm(b.max.x.0.saturating_add(r)),
            y: Nm(b.max.y.0.saturating_add(r)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bbox(x0: i64, y0: i64, x1: i64, y1: i64) -> BBox {
        BBox {
            min: Point {
                x: Nm(x0),
                y: Nm(y0),
            },
            max: Point {
                x: Nm(x1),
                y: Nm(y1),
            },
        }
    }

    #[test]
    fn closed_boxes_and_extreme_coordinates() {
        let index = ItemIndex::new(&[
            bbox(0, 0, 10, 10),
            bbox(10, 10, 20, 20),
            bbox(30, 30, 40, 40),
            bbox(i64::MIN, i64::MIN, i64::MIN + 1, i64::MIN + 1),
            bbox(i64::MAX - 1, i64::MAX - 1, i64::MAX, i64::MAX),
        ]);
        assert_eq!(index.len(), 5);
        assert_eq!(index.intersecting(bbox(10, 10, 10, 10)), vec![0, 1]);
        assert_eq!(index.intersecting(bbox(21, 21, 29, 29)), Vec::<u32>::new());
        assert_eq!(
            index.intersecting(inflate(bbox(25, 25, 25, 25), 5)),
            vec![1, 2]
        );
        assert_eq!(
            index.intersecting(inflate(bbox(26, 26, 26, 26), 5)),
            vec![2]
        );
        assert_eq!(
            index.intersecting(bbox(i64::MIN, i64::MIN, i64::MAX, i64::MAX)),
            vec![0, 1, 2, 3, 4]
        );
        assert_eq!(
            inflate(bbox(i64::MAX, 0, i64::MAX, 0), 3).max.x,
            Nm(i64::MAX)
        );
        assert!(ItemIndex::new(&[]).is_empty());
    }
}
