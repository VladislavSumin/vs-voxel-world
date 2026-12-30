use bevy::prelude::{Component, Vec3};
use vs_world::{BlockPos, ChunkPos, WorldId};

// При высотах 120–136 м верхний блок грунта и первая ячейка воздуха
// над ним всегда попадают в эти два слоя чанков.
const SURFACE_LAYERS: [i32; 2] = [7, 8];

/// Позиции чанков поверхности одной колонны снизу вверх.
pub(super) type ChunkColumn = [ChunkPos; 2];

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

/// Задаёт целевой квадрат колонн выбранного мира независимо от высоты центра.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ChunkLoadAnchor {
    world: WorldId,
    center_x: i32,
    center_z: i32,
    radius: u16,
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

    pub(super) fn world(self) -> WorldId {
        self.world
    }

    /// Квадрат расстояния от центра до колонны в плоскости XZ.
    pub(super) fn distance_squared(self, pos: ChunkPos) -> u64 {
        let dx = u64::from(self.center_x.abs_diff(pos.x()));
        let dz = u64::from(self.center_z.abs_diff(pos.z()));
        dx * dx + dz * dz
    }

    pub(super) fn positions_outside(self, other: Self) -> impl Iterator<Item = ChunkPos> {
        self.positions()
            .filter(move |&pos| !other.contains(self.world, pos))
    }

    pub(super) fn contains(self, world: WorldId, pos: ChunkPos) -> bool {
        let radius = u32::from(self.radius);
        self.world == world
            && self.center_x.abs_diff(pos.x()) <= radius
            && self.center_z.abs_diff(pos.z()) <= radius
            && SURFACE_LAYERS.contains(&pos.y())
    }

    /// Выдаёт оба слоя каждой колонны вместе, пропуская колонны за границами сетки.
    pub(super) fn columns(self) -> impl Iterator<Item = ChunkColumn> {
        let radius = i32::from(self.radius);
        let xs = self.center_x - radius..=self.center_x + radius;
        let zs = self.center_z - radius..=self.center_z + radius;
        let columns = zs.flat_map(move |z| xs.clone().map(move |x| (x, z)));
        columns.filter_map(|(x, z)| {
            let [lower, upper] = SURFACE_LAYERS.map(|y| ChunkPos::new(x, y, z));
            Some([lower?, upper?])
        })
    }

    pub(super) fn positions(self) -> impl Iterator<Item = ChunkPos> {
        self.columns().flatten()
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
        assert_eq!(below, area);
        assert!(!area.contains(WORLD, center));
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
            for pos in previous.positions_outside(current) {
                assert!(!target.contains(&pos));
                assert!(loaded.remove(&pos));
            }
            for pos in current.positions_outside(previous) {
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
