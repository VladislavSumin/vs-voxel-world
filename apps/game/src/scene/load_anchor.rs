use bevy::prelude::{Component, Vec3};
use vs_world::{BlockPos, ChunkPos, WorldId};

// При высотах 120–136 м верхний блок грунта и первая ячейка воздуха
// над ним всегда попадают в эти два слоя чанков.
const SURFACE_LAYERS: [i32; 2] = [7, 8];

/// Чанк, в который попадает точка, независимо от загрузки его данных.
/// Для нечисловых, бесконечных и выходящих за сетку координат возвращает `None`.
pub(crate) fn chunk_at(position: Vec3) -> Option<ChunkPos> {
    // В f32 значение i32::MAX округляется до 2³¹. Эту границу нужно исключить
    // до преобразования в i32, иначе точка попадёт в крайний блок мира.
    const LIMIT: f32 = -(i32::MIN as f32);
    let bounds = -LIMIT..LIMIT;
    if !position.to_array().iter().all(|v| bounds.contains(v)) {
        return None;
    }

    let cell = position.floor().as_ivec3();
    let (chunk, _) = BlockPos::new(cell.x, cell.y, cell.z).split();
    Some(chunk)
}

/// Удерживает в памяти квадрат колонн выбранного мира независимо от высоты центра.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ChunkLoadAnchor {
    world: WorldId,
    center_x: i32,
    center_z: i32,
    radius: u16,
}

/// При смене мира списки загрузки и выгрузки относятся к разным мирам.
pub(super) struct ChunkChanges {
    pub(super) loaded_world: WorldId,
    pub(super) loaded: Vec<ChunkPos>,
    pub(super) unloaded_world: WorldId,
    pub(super) unloaded: Vec<ChunkPos>,
}

impl ChunkLoadAnchor {
    pub(super) fn around(world: WorldId, center: ChunkPos, radius: u16) -> Self {
        Self {
            world,
            center_x: center.x(),
            center_z: center.z(),
            radius,
        }
    }

    pub(super) fn with_center(self, center: ChunkPos) -> Self {
        Self::around(self.world, center, self.radius)
    }

    /// Возвращает разницу областей или `None`, если область не изменилась.
    /// Без предыдущей области в список загрузки попадают все позиции.
    pub(super) fn changes_from(self, previous: Option<Self>) -> Option<ChunkChanges> {
        let Some(previous) = previous else {
            return Some(ChunkChanges {
                loaded_world: self.world,
                loaded: self.positions().collect(),
                unloaded_world: self.world,
                unloaded: Vec::new(),
            });
        };
        if self == previous {
            return None;
        }

        Some(ChunkChanges {
            loaded_world: self.world,
            loaded: self.positions_outside(previous),
            unloaded_world: previous.world,
            unloaded: previous.positions_outside(self),
        })
    }

    fn positions_outside(self, other: Self) -> Vec<ChunkPos> {
        // Даже при совпадении координат у разных миров нет общих чанков.
        if self.world != other.world {
            return self.positions().collect();
        }
        self.positions()
            .filter(|&pos| !other.contains(pos))
            .collect()
    }

    fn contains(self, pos: ChunkPos) -> bool {
        let radius = u32::from(self.radius);
        self.center_x.abs_diff(pos.x()) <= radius
            && self.center_z.abs_diff(pos.z()) <= radius
            && SURFACE_LAYERS.contains(&pos.y())
    }

    /// Обходит оба слоя каждой колонны, пропуская позиции за границами сетки.
    pub(super) fn positions(self) -> impl Iterator<Item = ChunkPos> {
        let radius = i32::from(self.radius);
        let xs = self.center_x - radius..=self.center_x + radius;
        let zs = self.center_z - radius..=self.center_z + radius;
        let columns = zs.flat_map(move |z| xs.clone().map(move |x| (x, z)));
        columns.flat_map(|(x, z)| {
            SURFACE_LAYERS
                .into_iter()
                .filter_map(move |y| ChunkPos::new(x, y, z))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{BlockPos, ChunkLoadAnchor, ChunkPos, Vec3, WorldId, chunk_at};
    use bevy::platform::collections::HashSet;

    const WORLD: WorldId = WorldId::new(1).unwrap();

    #[test]
    fn chunk_at_floors_coordinates_at_chunk_boundaries() {
        for (point, expected) in [
            (Vec3::new(-16.01, -16.0, -0.01), [-2, -1, -1]),
            (Vec3::new(0.0, 15.99, 16.0), [0, 0, 1]),
            (Vec3::new(31.9, -32.01, 48.0), [1, -3, 3]),
        ] {
            let pos = chunk_at(point).unwrap();
            assert_eq!([pos.x(), pos.y(), pos.z()], expected, "{point}");
        }
    }

    #[test]
    fn chunk_at_rejects_invalid_coordinates_before_integer_conversion() {
        let min = i32::MIN as f32;
        let end = i32::MAX as f32;
        assert!(chunk_at(Vec3::new(min, 0.0, end.next_down())).is_some());
        for point in [
            Vec3::new(min.next_down(), 0.0, 0.0),
            Vec3::new(0.0, end, 0.0),
            Vec3::new(0.0, 0.0, f32::NAN),
            Vec3::splat(f32::INFINITY),
            Vec3::splat(f32::NEG_INFINITY),
        ] {
            assert_eq!(chunk_at(point), None, "{point}");
        }
    }

    #[test]
    fn anchor_covers_each_surface_chunk_once_at_any_height() {
        let center = ChunkPos::new(-4, 12, 2).unwrap();
        let area = ChunkLoadAnchor::around(WORLD, center, 1);
        let below = area.with_center(ChunkPos::new(-4, -1, 2).unwrap());
        assert!(below.changes_from(Some(area)).is_none());
        assert!(!area.contains(center));
        let mut seen = HashSet::new();
        for pos in area.positions() {
            assert!((-5..=-3).contains(&pos.x()));
            assert!((1..=3).contains(&pos.z()));
            assert!(matches!(pos.y(), 7 | 8));
            assert!(seen.insert(pos), "{pos:?}");
        }
        assert_eq!(seen.len(), 18);

        let column = ChunkLoadAnchor::around(WORLD, center, 0);
        assert_eq!(
            column.positions().collect::<Vec<_>>(),
            [
                ChunkPos::new(-4, 7, 2).unwrap(),
                ChunkPos::new(-4, 8, 2).unwrap()
            ]
        );
    }

    #[test]
    fn moving_anchor_changes_only_chunks_outside_the_overlap() {
        let area = |x, z| ChunkLoadAnchor::around(WORLD, ChunkPos::new(x, 12, z).unwrap(), 1);
        let (corner, _) = BlockPos::new(i32::MIN, 0, i32::MAX).split();
        let edge = area(corner.x(), corner.z());
        let inside = area(corner.x() + 1, corner.z() - 1);

        for (previous, current) in [
            (area(-1, 0), area(0, 0)), // Переход через ноль.
            (area(0, 0), area(-1, 1)), // Диагональ.
            (area(0, 0), area(0, -3)), // Нет общих чанков.
            (inside, edge),
            (edge, inside),
        ] {
            let mut loaded: HashSet<_> = previous.positions().collect();
            let target: HashSet<_> = current.positions().collect();
            let changes = current.changes_from(Some(previous)).unwrap();
            for pos in changes.unloaded {
                assert!(!target.contains(&pos));
                assert!(loaded.remove(&pos));
            }
            for pos in changes.loaded {
                assert!(loaded.insert(pos));
            }
            assert_eq!(loaded, target);
        }
    }

    #[test]
    fn anchor_clips_columns_at_the_world_edges() {
        let (corner, _) = BlockPos::new(i32::MIN, 0, i32::MAX).split();
        let area = ChunkLoadAnchor::around(WORLD, corner, 1);
        // В углу сетки из квадрата 3 × 3 остаются четыре колонны.
        let positions: HashSet<_> = area.positions().collect();
        assert_eq!(positions.len(), 8);
        for pos in positions {
            assert!(pos.x().abs_diff(corner.x()) <= 1);
            assert!(pos.z().abs_diff(corner.z()) <= 1);
        }
    }
}
