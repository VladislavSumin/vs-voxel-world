use std::sync::Arc;
use vs_world::{Chunk, ChunkPos, CubeFace, VoxelWorld};

/// Снимки соседей по шести граням чанка в одном мире.
/// `None` означает, что сосед не загружен или направление ведёт за пределы сетки.
#[derive(Default)]
pub(crate) struct ChunkNeighbors {
    pos_x: Option<Arc<Chunk>>,
    neg_x: Option<Arc<Chunk>>,
    pos_y: Option<Arc<Chunk>>,
    neg_y: Option<Arc<Chunk>>,
    pos_z: Option<Arc<Chunk>>,
    neg_z: Option<Arc<Chunk>>,
}

impl ChunkNeighbors {
    /// Получаем снимки один раз, чтобы обход граничных блоков не обращался к миру.
    pub(crate) fn from_world(world: &VoxelWorld, pos: ChunkPos) -> Self {
        let neighbor = |face| world.snapshot_chunk(pos.neighbor(face)?);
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
    pub(super) fn splat(chunk: &Arc<Chunk>) -> Self {
        Self {
            pos_x: Some(Arc::clone(chunk)),
            neg_x: Some(Arc::clone(chunk)),
            pos_y: Some(Arc::clone(chunk)),
            neg_y: Some(Arc::clone(chunk)),
            pos_z: Some(Arc::clone(chunk)),
            neg_z: Some(Arc::clone(chunk)),
        }
    }

    pub(super) fn get(&self, face: CubeFace) -> Option<&Chunk> {
        match face {
            CubeFace::PosX => &self.pos_x,
            CubeFace::NegX => &self.neg_x,
            CubeFace::PosY => &self.pos_y,
            CubeFace::NegY => &self.neg_y,
            CubeFace::PosZ => &self.pos_z,
            CubeFace::NegZ => &self.neg_z,
        }
        .as_deref()
    }
}
