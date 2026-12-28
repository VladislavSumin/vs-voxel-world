/// Сторона куба по направлению внешней нормали в мировых осях.
/// Одинаково задаёт направление шага для вокселя, блока и чанка.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CubeFace {
    PosX,
    NegX,
    PosY,
    NegY,
    PosZ,
    NegZ,
}

impl CubeFace {
    /// Все шесть сторон куба.
    pub const ALL: [Self; 6] = [
        Self::PosX,
        Self::NegX,
        Self::PosY,
        Self::NegY,
        Self::PosZ,
        Self::NegZ,
    ];

    /// Встречная сторона соседней ячейки.
    pub const fn opposite(self) -> Self {
        match self {
            Self::PosX => Self::NegX,
            Self::NegX => Self::PosX,
            Self::PosY => Self::NegY,
            Self::NegY => Self::PosY,
            Self::PosZ => Self::NegZ,
            Self::NegZ => Self::PosZ,
        }
    }

    /// Смещение к соседу на одну ячейку в порядке X, Y, Z.
    pub const fn offset(self) -> [i8; 3] {
        match self {
            Self::PosX => [1, 0, 0],
            Self::NegX => [-1, 0, 0],
            Self::PosY => [0, 1, 0],
            Self::NegY => [0, -1, 0],
            Self::PosZ => [0, 0, 1],
            Self::NegZ => [0, 0, -1],
        }
    }

    /// Проверяет переполнение координат. Размер сетки учитывает конструктор позиции.
    pub(crate) fn step_from(self, x: u8, y: u8, z: u8) -> Option<[u8; 3]> {
        let [dx, dy, dz] = self.offset();
        Some([
            x.checked_add_signed(dx)?,
            y.checked_add_signed(dy)?,
            z.checked_add_signed(dz)?,
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::CubeFace::{NegX, NegY, NegZ, PosX, PosY, PosZ};
    use crate::BlockNeighbor::{AdjacentChunk, SameChunk};
    use crate::{LocalBlockPos, LocalVoxelPos};

    #[test]
    fn local_neighbors_distinguish_block_and_chunk_boundaries() {
        // Вдали от рёбер только шаг через выбранную грань выводит за границу сетки.
        for (face, [vx, vy, vz], [bx, by, bz], [nx, ny, nz]) in [
            (PosX, [3, 1, 2], [15, 1, 2], [0, 1, 2]),
            (NegX, [0, 1, 2], [0, 1, 2], [15, 1, 2]),
            (PosY, [2, 3, 1], [2, 15, 1], [2, 0, 1]),
            (NegY, [2, 0, 1], [2, 0, 1], [2, 15, 1]),
            (PosZ, [1, 2, 3], [1, 2, 15], [1, 2, 0]),
            (NegZ, [1, 2, 0], [1, 2, 0], [1, 2, 15]),
        ] {
            let voxel = LocalVoxelPos::new(vx, vy, vz).unwrap();
            let block = LocalBlockPos::new(bx, by, bz).unwrap();
            let across = LocalBlockPos::new(nx, ny, nz).unwrap();
            assert_eq!(voxel.neighbor(face), None);
            assert_eq!(block.neighbor(face), AdjacentChunk(across));

            let inner_voxel = voxel.neighbor(face.opposite()).unwrap();
            let SameChunk(inner_block) = block.neighbor(face.opposite()) else {
                panic!("Expected a neighbor inside the chunk");
            };
            assert_eq!(inner_voxel.neighbor(face), Some(voxel));
            assert_eq!(inner_block.neighbor(face), SameChunk(block));
        }
    }
}
