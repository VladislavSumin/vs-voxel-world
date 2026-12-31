use bevy::prelude::Component;
use std::ops::Range;
use vs_world::{BlockPos, ChunkPos, VoxelWorld, WorldId, iter_set_bits};

// При высотах 120–136 м верхний блок грунта и первая ячейка воздуха
// над ним всегда попадают в эти два слоя чанков.
const SURFACE_LAYERS: [i32; 2] = [7, 8];

/// Число колонн в одной маске загруженных чанков или запущенных задач.
pub(super) const X_MASK_WIDTH: i32 = u64::BITS as i32;

/// Позиции чанков поверхности одной колонны снизу вверх.
pub(super) type ChunkColumn = [ChunkPos; 2];

/// Задаёт целевой квадрат колонн выбранного мира независимо от высоты центра.
///
/// Радиус отсчитывается от центра в обе стороны по X и Z, поэтому длина стороны
/// квадрата — `2 * radius + 1` колонн. При радиусе 0 загружается только центральная
/// колонна, при 1 — квадрат 3 × 3, при 2 — 5 × 5. На краю мира область обрезается
/// по границам сетки чанков.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkLoadAnchor {
    world: WorldId,
    center_x: i32,
    center_z: i32,
    radius: u16,
}

impl ChunkLoadAnchor {
    /// Радиус задаётся в чанках по каждой горизонтальной оси, включая обе границы.
    pub fn around(world: WorldId, center: ChunkPos, radius: u16) -> Self {
        Self {
            world,
            center_x: center.x(),
            center_z: center.z(),
            radius,
        }
    }

    /// Сдвигает центр по X и Z, сохраняя мир и радиус.
    pub fn with_center(self, center: ChunkPos) -> Self {
        Self::around(self.world, center, self.radius)
    }

    /// Перечисляет чанки обоих слоёв поверхности в пределах сетки мира.
    pub fn positions(self) -> impl Iterator<Item = ChunkPos> {
        self.columns().flatten()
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

    /// Перечисляет позиции вне другой области в том же порядке, что и `positions()`.
    /// При сдвиге на одну колонну обходим только строки и выходящую полосу.
    pub(super) fn positions_outside(self, other: Self) -> impl Iterator<Item = ChunkPos> {
        let [xs, zs] = self.column_ranges();
        let [other_xs, other_zs] = other.column_ranges();

        zs.flat_map(move |z| {
            // Вычитаем из строки один интервал по X. Без пересечения остаётся вся строка.
            let (left, right) = if self.world == other.world && other_zs.contains(&z) {
                (
                    xs.start..xs.end.min(other_xs.start),
                    xs.start.max(other_xs.end)..xs.end,
                )
            } else {
                (xs.clone(), 0..0)
            };
            left.chain(right).filter_map(move |x| surface_column(x, z))
        })
        .flatten()
    }

    pub(super) fn contains(self, world: WorldId, pos: ChunkPos) -> bool {
        let radius = u32::from(self.radius);
        self.world == world
            && self.center_x.abs_diff(pos.x()) <= radius
            && self.center_z.abs_diff(pos.z()) <= radius
            && SURFACE_LAYERS.contains(&pos.y())
    }

    /// Диапазоны X и Z в пределах сетки чанков. Правая граница не входит в диапазон.
    fn column_ranges(self) -> [Range<i32>; 2] {
        const MIN: i32 = BlockPos::new(i32::MIN, 0, 0).split().0.x();
        const MAX: i32 = BlockPos::new(i32::MAX, 0, 0).split().0.x();
        let radius = i32::from(self.radius);
        [self.center_x, self.center_z]
            .map(|center| (center - radius).max(MIN)..(center + radius).min(MAX) + 1)
    }

    /// Выдаёт оба слоя каждой колонны вместе.
    pub(super) fn columns(self) -> impl Iterator<Item = ChunkColumn> {
        let [xs, zs] = self.column_ranges();
        zs.flat_map(move |z| xs.clone().filter_map(move |x| surface_column(x, z)))
    }

    /// Выдаёт ещё не запрошенные колонны, в которых отсутствует хотя бы один слой.
    /// `requested_x_mask` получает нижний чанк в начале группы и возвращает маску
    /// запущенных задач с тем же выравниванием, что у [`VoxelWorld::loaded_x_mask`].
    pub(super) fn missing_columns(
        self,
        world: &VoxelWorld,
        requested_x_mask: impl Fn(ChunkPos) -> u64,
    ) -> impl Iterator<Item = ChunkColumn> {
        let [xs, zs] = self.column_ranges();
        let first_x = xs.start.div_euclid(X_MASK_WIDTH) * X_MASK_WIDTH;
        let groups = (first_x..xs.end).step_by(X_MASK_WIDTH as usize);

        zs.flat_map(move |z| groups.clone().filter_map(move |x| surface_column(x, z)))
            .flat_map(move |[lower, upper]| {
                let x = lower.x();
                let loaded = world.loaded_x_mask(lower) & world.loaded_x_mask(upper);

                // В первой и последней группе отсекаем биты за границами якоря.
                // Каждая группа пересекает область, поэтому оба сдвига меньше 64.
                let skip_left = (xs.start - x).max(0);
                let skip_right = (x + X_MASK_WIDTH - xs.end).max(0);
                let bounds = (u64::MAX << skip_left) & (u64::MAX >> skip_right);
                let mut missing = bounds & !loaded;
                if missing != 0 {
                    missing &= !requested_x_mask(lower);
                }
                iter_set_bits(missing)
                    .filter_map(move |bit| surface_column(x + i32::from(bit), lower.z()))
            })
    }
}

fn surface_column(x: i32, z: i32) -> Option<ChunkColumn> {
    let [lower, upper] = SURFACE_LAYERS.map(|y| ChunkPos::new(x, y, z));
    Some([lower?, upper?])
}

#[cfg(test)]
mod tests {
    use super::ChunkLoadAnchor;
    use bevy::platform::collections::HashSet;
    use vs_world::{BlockPos, Chunk, ChunkPos, VoxelWorld, WorldId};

    const WORLD: WorldId = WorldId::new(1).unwrap();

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
    fn missing_columns_match_individual_lookups_across_aligned_groups() {
        let mut world = VoxelWorld::new();
        // При X = −1 загружен только верхний слой, при X = 0 — только нижний.
        for x in [-65, -64, -1, 0, 63, 64] {
            for y in [7, 8] {
                if (x, y) != (-1, 7) && (x, y) != (0, 8) {
                    let pos = ChunkPos::new(x, y, -1).unwrap();
                    assert!(world.try_insert_chunk(pos, Chunk::new()).is_ok());
                }
            }
        }

        let (min, _) = BlockPos::new(i32::MIN, 0, 0).split();
        let (max, _) = BlockPos::new(i32::MAX, 0, 0).split();
        for (x, radius) in [(-1, 0), (63, 0), (-1, 65), (min.x(), 2), (max.x(), 2)] {
            let center = ChunkPos::new(x, 7, -1).unwrap();
            let area = ChunkLoadAnchor::around(WORLD, center, radius);
            let expected = area
                .columns()
                .filter(|column| column.iter().any(|&pos| world.get_chunk(pos).is_none()));
            assert!(area.missing_columns(&world, |_| 0).eq(expected), "{area:?}");
        }
    }

    #[test]
    fn positions_outside_match_full_filter_in_order() {
        let area =
            |x, z, radius| ChunkLoadAnchor::around(WORLD, ChunkPos::new(x, 12, z).unwrap(), radius);
        let origin = area(0, 0, 1);
        let other_world = ChunkLoadAnchor {
            world: WorldId::new(2).unwrap(),
            ..origin
        };
        let (corner, _) = BlockPos::new(i32::MIN, 0, i32::MAX).split();
        let edge = area(corner.x(), corner.z(), 1);
        let inside = area(corner.x() + 1, corner.z() - 1, 1);

        for (a, b) in [
            (origin, origin),
            (origin, area(-1, 0, 1)),
            (origin, area(0, 1, 1)),
            (origin, area(-1, 1, 1)),
            (origin, area(3, 0, 1)),
            (origin, area(0, -3, 1)),
            (origin, area(0, 0, 0)), // В средней строке остаются два отрезка.
            (origin, area(2, -1, 2)),
            (origin, other_world),
            (inside, edge),
        ] {
            for (previous, current) in [(a, b), (b, a)] {
                let expected = previous
                    .positions()
                    .filter(|&pos| !current.contains(previous.world(), pos));
                assert_eq!(
                    previous.positions_outside(current).collect::<Vec<_>>(),
                    expected.collect::<Vec<_>>(),
                    "{previous:?} -> {current:?}"
                );
            }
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
