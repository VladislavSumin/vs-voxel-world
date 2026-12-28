use crate::{Chunk, ChunkPos};
use foldhash::HashMap;
use std::collections::hash_map::Entry;

/// Загруженные чанки одного игрового мира.
///
/// Вызывающий код отвечает за то, чтобы ID блоков во всех чанках
/// относились к одному [реестру](crate::BlockRegistry).
///
/// ```
/// use vs_world::{BlockPos, Chunk, VoxelWorld};
///
/// let mut world = VoxelWorld::new();
/// let (pos, local) = BlockPos::new(-1, 128, 17).split();
///
/// // До загрузки чанка содержимое ячейки неизвестно.
/// assert!(world.get_chunk(pos).is_none());
/// assert!(world.try_insert_chunk(pos, Chunk::new()).is_ok());
///
/// // Теперь чанк доступен, а в ячейке воздух.
/// let chunk = world.get_chunk(pos).unwrap();
/// assert_eq!(chunk.get(local), None);
/// ```
#[derive(Default)]
pub struct VoxelWorld {
    chunks: HashMap<ChunkPos, Chunk>,
}

impl VoxelWorld {
    /// Создаёт мир без загруженных чанков.
    pub fn new() -> Self {
        Self::default()
    }

    /// Возвращает ссылку на чанк или `None`, если он не загружен.
    pub fn get_chunk(&self, pos: ChunkPos) -> Option<&Chunk> {
        self.chunks.get(&pos)
    }

    /// Возвращает изменяемую ссылку на чанк. Отсутствующий чанк не создаётся.
    pub fn get_chunk_mut(&mut self, pos: ChunkPos) -> Option<&mut Chunk> {
        self.chunks.get_mut(&pos)
    }

    /// Добавляет чанк, если его координаты свободны.
    ///
    /// Если чанк уже загружен, оставляет его без изменений и возвращает
    /// переданный чанк в `Err`.
    pub fn try_insert_chunk(&mut self, pos: ChunkPos, chunk: Chunk) -> Result<(), Chunk> {
        match self.chunks.entry(pos) {
            Entry::Vacant(entry) => {
                entry.insert(chunk);
                Ok(())
            }
            Entry::Occupied(_) => Err(chunk),
        }
    }

    /// Извлекает чанк из мира и передаёт владение вызывающему коду.
    /// Возвращает `None`, если чанк не загружен.
    pub fn remove_chunk(&mut self, pos: ChunkPos) -> Option<Chunk> {
        self.chunks.remove(&pos)
    }
}

#[cfg(test)]
mod tests {
    use super::VoxelWorld;
    use crate::{BlockRegistry, BlockState, BlockType, Chunk, ChunkPos, LocalBlockPos};

    fn blocks() -> (BlockState, BlockState) {
        let registry = BlockRegistry::new(vec![
            BlockType { key: "vs:stone" },
            BlockType { key: "vs:wood" },
        ])
        .unwrap();
        (
            BlockState::full(registry.id("vs:stone").unwrap()),
            BlockState::full(registry.id("vs:wood").unwrap()),
        )
    }

    #[test]
    fn editing_and_removing_a_chunk_preserves_its_vertical_neighbor() {
        let (stone, wood) = blocks();
        let lower = ChunkPos::new(-1, 7, 2).unwrap();
        let upper = ChunkPos::new(-1, 8, 2).unwrap();
        let cell = LocalBlockPos::new(15, 0, 1).unwrap();
        let mut world = VoxelWorld::new();

        let mut bottom = Chunk::new();
        bottom.set(cell, Some(stone));
        assert!(world.try_insert_chunk(lower, bottom).is_ok());
        assert!(world.get_chunk_mut(upper).is_none());
        assert!(world.try_insert_chunk(upper, Chunk::new()).is_ok());
        assert_eq!(world.get_chunk(upper).unwrap().get(cell), None);

        world.get_chunk_mut(upper).unwrap().set(cell, Some(wood));
        let removed = world.remove_chunk(upper).unwrap();
        assert_eq!(removed.get(cell), Some(wood));
        assert!(world.get_chunk(upper).is_none());
        assert!(world.remove_chunk(upper).is_none());
        assert_eq!(world.get_chunk(lower).unwrap().get(cell), Some(stone));
    }

    #[test]
    fn occupied_position_preserves_the_loaded_chunk_and_returns_the_incoming_one() {
        let (stone, wood) = blocks();
        let pos = ChunkPos::new(0, 0, 0).unwrap();
        let cell = LocalBlockPos::new(1, 2, 3).unwrap();
        let mut world = VoxelWorld::new();
        let mut loaded = Chunk::new();
        loaded.set(cell, Some(stone));
        assert!(world.try_insert_chunk(pos, loaded).is_ok());

        let mut incoming = Chunk::new();
        incoming.set(cell, Some(wood));
        let rejected = world.try_insert_chunk(pos, incoming).unwrap_err();
        assert_eq!(rejected.get(cell), Some(wood));
        assert_eq!(world.get_chunk(pos).unwrap().get(cell), Some(stone));
    }
}
