use vs_world::{Chunk, ChunkPos, CubeFace, VoxelWorld};

/// Соседи по шести граням чанка в одном мире.
/// `None` означает, что сосед не загружен или направление ведёт за пределы сетки.
#[derive(Default)]
pub(crate) struct ChunkNeighbors<'a> {
    pos_x: Option<&'a Chunk>,
    neg_x: Option<&'a Chunk>,
    pos_y: Option<&'a Chunk>,
    neg_y: Option<&'a Chunk>,
    pos_z: Option<&'a Chunk>,
    neg_z: Option<&'a Chunk>,
}

impl<'a> ChunkNeighbors<'a> {
    /// Ищем соседей один раз перед построением меша, чтобы при обходе
    /// граничных блоков не обращаться к хеш-таблице мира.
    pub(crate) fn from_world(world: &'a VoxelWorld, pos: ChunkPos) -> Self {
        let neighbor = |face| pos.neighbor(face).and_then(|next| world.get_chunk(next));
        Self {
            pos_x: neighbor(CubeFace::PosX),
            neg_x: neighbor(CubeFace::NegX),
            pos_y: neighbor(CubeFace::PosY),
            neg_y: neighbor(CubeFace::NegY),
            pos_z: neighbor(CubeFace::PosZ),
            neg_z: neighbor(CubeFace::NegZ),
        }
    }

    /// Использует один и тот же чанк со всех сторон.
    #[cfg(test)]
    pub(super) fn splat(chunk: &'a Chunk) -> Self {
        Self {
            pos_x: Some(chunk),
            neg_x: Some(chunk),
            pos_y: Some(chunk),
            neg_y: Some(chunk),
            pos_z: Some(chunk),
            neg_z: Some(chunk),
        }
    }

    pub(super) fn get(&self, face: CubeFace) -> Option<&Chunk> {
        match face {
            CubeFace::PosX => self.pos_x,
            CubeFace::NegX => self.neg_x,
            CubeFace::PosY => self.pos_y,
            CubeFace::NegY => self.neg_y,
            CubeFace::PosZ => self.pos_z,
            CubeFace::NegZ => self.neg_z,
        }
    }
}
