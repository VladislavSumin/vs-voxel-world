use crate::{CHUNK_EDGE, CubeFace, LocalBlockPos};

const EDGE: i32 = CHUNK_EDGE as i32;

/// Глобальные координаты метровой ячейки в пределах одного игрового мира.
///
/// Каждая ось допускает весь диапазон `i32`. Ограничения на высоту
/// строительства применяются отдельно от адресации.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockPos {
    x: i32,
    y: i32,
    z: i32,
}

impl BlockPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    pub const fn x(self) -> i32 {
        self.x
    }

    pub const fn y(self) -> i32 {
        self.y
    }

    pub const fn z(self) -> i32 {
        self.z
    }

    /// Возвращает координаты чанка и положение ячейки внутри него.
    ///
    /// Евклидово деление даёт неотрицательный остаток даже для отрицательных
    /// координат. Например, для X = −1 получаем чанк −1 и локальный индекс 15.
    ///
    /// ```
    /// use vs_world::BlockPos;
    ///
    /// let block = BlockPos::new(-1, 128, 17);
    /// let (chunk, local) = block.split();
    /// assert_eq!((chunk.x(), chunk.y(), chunk.z()), (-1, 8, 1));
    /// assert_eq!((local.x(), local.y(), local.z()), (15, 0, 1));
    /// assert_eq!(chunk.block_pos(local), block);
    /// ```
    pub const fn split(self) -> (ChunkPos, LocalBlockPos) {
        let chunk = ChunkPos {
            x: self.x.div_euclid(EDGE),
            y: self.y.div_euclid(EDGE),
            z: self.z.div_euclid(EDGE),
        };
        let local = LocalBlockPos::new(
            self.x.rem_euclid(EDGE) as u8,
            self.y.rem_euclid(EDGE) as u8,
            self.z.rem_euclid(EDGE) as u8,
        )
        .expect("Euclidean remainders must fit within the chunk");

        (chunk, local)
    }
}

/// Координаты чанка в сетке одного игрового мира.
///
/// Для любой ячейки этого чанка можно получить [`BlockPos`] без переполнения.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChunkPos {
    x: i32,
    y: i32,
    z: i32,
}

impl ChunkPos {
    /// Возвращает `None`, если хотя бы по одной оси чанк выходит за границы
    /// сетки блоков. При ребре 16 допустимы координаты от −2²⁷ до 2²⁷ − 1.
    pub const fn new(x: i32, y: i32, z: i32) -> Option<Self> {
        const fn in_bounds(coordinate: i32) -> bool {
            // Ребро чанка — степень двойки, поэтому диапазон i32 делится на целые чанки.
            coordinate >= i32::MIN / EDGE && coordinate <= i32::MAX / EDGE
        }

        if !in_bounds(x) || !in_bounds(y) || !in_bounds(z) {
            return None;
        }

        Some(Self { x, y, z })
    }

    pub const fn x(self) -> i32 {
        self.x
    }

    pub const fn y(self) -> i32 {
        self.y
    }

    pub const fn z(self) -> i32 {
        self.z
    }

    /// Возвращает позицию соседнего чанка за гранью `face` независимо от его загрузки.
    /// За пределами сетки блоков возвращает `None`.
    pub const fn neighbor(self, face: CubeFace) -> Option<Self> {
        let [dx, dy, dz] = face.offset();
        // Диапазон координат чанков уже диапазона i32, поэтому шаг на единицу безопасен.
        Self::new(self.x + dx as i32, self.y + dy as i32, self.z + dz as i32)
    }

    /// Восстанавливает глобальные координаты ячейки по её положению в чанке.
    /// Обратное преобразование для [`BlockPos::split`].
    pub const fn block_pos(self, local: LocalBlockPos) -> BlockPos {
        BlockPos::new(
            self.x * EDGE + local.x() as i32,
            self.y * EDGE + local.y() as i32,
            self.z * EDGE + local.z() as i32,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{BlockPos, ChunkPos};
    use crate::{CHUNK_EDGE, CubeFace, LocalBlockPos};

    #[test]
    fn splits_across_chunk_boundaries_on_each_axis() {
        for ((x, y, z), expected_chunk, expected_local) in [
            ((-17, -16, -15), (-2, -1, -1), (15, 0, 1)),
            ((-1, 0, 15), (-1, 0, 0), (15, 0, 15)),
            ((16, 17, -1), (1, 1, -1), (0, 1, 15)),
            ((127, 512, -16), (7, 32, -1), (15, 0, 0)),
        ] {
            let block = BlockPos::new(x, y, z);
            let (chunk, local) = block.split();
            assert_eq!((chunk.x(), chunk.y(), chunk.z()), expected_chunk);
            assert_eq!((local.x(), local.y(), local.z()), expected_local);
            let restored = chunk.block_pos(local);
            assert_eq!((restored.x(), restored.y(), restored.z()), (x, y, z));
        }
    }

    #[test]
    fn every_local_position_round_trips_through_global_coordinates() {
        for (cx, cy, cz) in [(-3, 8, 1), (0, 0, 0), (2, -1, -7)] {
            let chunk = ChunkPos::new(cx, cy, cz).unwrap();
            for y in 0..CHUNK_EDGE {
                for z in 0..CHUNK_EDGE {
                    for x in 0..CHUNK_EDGE {
                        let local = LocalBlockPos::new(x, y, z).unwrap();
                        assert_eq!(chunk.block_pos(local).split(), (chunk, local));
                    }
                }
            }
        }
    }

    #[test]
    fn chunk_neighbors_follow_faces_and_stop_at_grid_limits() {
        let pos = ChunkPos::new(-1, -3, 7).unwrap();
        let (min, _) = BlockPos::new(i32::MIN, i32::MIN, i32::MIN).split();
        let (max, _) = BlockPos::new(i32::MAX, i32::MAX, i32::MAX).split();
        for (face, x, y, z) in [
            (CubeFace::PosX, 0, -3, 7),
            (CubeFace::PosY, -1, -2, 7),
            (CubeFace::PosZ, -1, -3, 8),
        ] {
            let next = ChunkPos::new(x, y, z).unwrap();
            assert_eq!(pos.neighbor(face), Some(next));
            assert_eq!(next.neighbor(face.opposite()), Some(pos));
            assert_eq!(min.neighbor(face.opposite()), None);
            assert_eq!(max.neighbor(face), None);
        }
    }

    #[test]
    fn chunk_bounds_cover_exactly_the_full_block_range() {
        let min = -(1 << 27);
        let max = (1 << 27) - 1;
        for (b, c, offset) in [(i32::MIN, min, 0), (i32::MAX, max, CHUNK_EDGE - 1)] {
            let block = BlockPos::new(b, b, b);
            let chunk = ChunkPos::new(c, c, c).unwrap();
            let local = LocalBlockPos::new(offset, offset, offset).unwrap();
            assert_eq!(block.split(), (chunk, local));
            assert_eq!(chunk.block_pos(local), block);
        }

        for invalid in [min - 1, max + 1] {
            assert_eq!(ChunkPos::new(invalid, 0, 0), None);
            assert_eq!(ChunkPos::new(0, invalid, 0), None);
            assert_eq!(ChunkPos::new(0, 0, invalid), None);
        }
    }
}
