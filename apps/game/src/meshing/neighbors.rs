use vs_world::{Chunk, CubeFace};

/// Соседи по шести граням чанка в одном мире.
/// `None` означает, что чанк не загружен. По умолчанию неизвестны все соседи.
#[derive(Default)]
pub(crate) struct ChunkNeighbors<'a> {
    pub(crate) pos_x: Option<&'a Chunk>,
    pub(crate) neg_x: Option<&'a Chunk>,
    pub(crate) pos_y: Option<&'a Chunk>,
    pub(crate) neg_y: Option<&'a Chunk>,
    pub(crate) pos_z: Option<&'a Chunk>,
    pub(crate) neg_z: Option<&'a Chunk>,
}

impl<'a> ChunkNeighbors<'a> {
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
