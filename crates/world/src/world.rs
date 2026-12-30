use crate::{BlockPos, BlockState, Chunk, ChunkPos};
use foldhash::HashMap;
use std::collections::hash_map::Entry;
use std::sync::Arc;
use thiserror::Error;

/// Содержимое ячейки недоступно, поскольку её чанк не загружен.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("Chunk {pos:?} is not loaded")]
pub struct ChunkNotLoaded {
    /// Координаты отсутствующего чанка в выбранном мире.
    pub pos: ChunkPos,
}

/// Загруженные чанки одного игрового мира.
///
/// Вызывающий код отвечает за то, чтобы ID блоков во всех чанках
/// относились к одному [реестру](crate::BlockRegistry).
///
/// ```
/// use vs_world::{BlockPos, BlockRegistry, BlockState, BlockType, Chunk, ChunkNotLoaded, VoxelWorld};
///
/// let registry = BlockRegistry::new(vec![BlockType { key: "vs:stone" }]).unwrap();
/// let stone = BlockState::full(registry.id("vs:stone").unwrap());
/// let mut world = VoxelWorld::new();
/// let pos = BlockPos::new(-1, 128, 17);
/// let (chunk_pos, _) = pos.split();
///
/// // До загрузки чанка содержимое ячейки неизвестно.
/// assert_eq!(world.get_block(pos), Err(ChunkNotLoaded { pos: chunk_pos }));
/// assert!(world.try_insert_chunk(chunk_pos, Chunk::new()).is_ok());
///
/// // В новом чанке ячейка заполнена воздухом. Поставим в неё камень.
/// assert_eq!(world.get_block(pos)?, None);
/// world.set_block(pos, Some(stone))?;
/// assert_eq!(world.get_block(pos)?, Some(stone));
/// # Ok::<(), ChunkNotLoaded>(())
/// ```
#[derive(Default)]
pub struct VoxelWorld {
    chunks: HashMap<ChunkPos, Arc<Chunk>>,
}

impl VoxelWorld {
    /// Создаёт мир без загруженных чанков.
    pub fn new() -> Self {
        Self::default()
    }

    /// Возвращает ссылку на чанк или `None`, если он не загружен.
    pub fn get_chunk(&self, pos: ChunkPos) -> Option<&Chunk> {
        self.chunks.get(&pos).map(Arc::as_ref)
    }

    /// Возвращает снимок чанка без копирования его содержимого или `None`, если чанк не загружен.
    ///
    /// Снимок сохраняет данные на момент вызова даже после правок и выгрузки чанка.
    /// Для чтения в пределах заимствования мира достаточно [`get_chunk`](Self::get_chunk).
    pub fn snapshot_chunk(&self, pos: ChunkPos) -> Option<Arc<Chunk>> {
        self.chunks.get(&pos).cloned()
    }

    /// Возвращает изменяемую ссылку на чанк. Отсутствующий чанк не создаётся.
    ///
    /// Если текущие данные удерживает [снимок](Self::snapshot_chunk), мир копирует
    /// чанк уже при выдаче ссылки, даже если вызывающий код ничего не запишет.
    pub fn get_chunk_mut(&mut self, pos: ChunkPos) -> Option<&mut Chunk> {
        self.chunks.get_mut(&pos).map(Arc::make_mut)
    }

    /// Добавляет чанк, если его координаты свободны.
    ///
    /// Если чанк уже загружен, оставляет его без изменений и возвращает
    /// переданный чанк в `Err`.
    pub fn try_insert_chunk(&mut self, pos: ChunkPos, chunk: Chunk) -> Result<(), Chunk> {
        match self.chunks.entry(pos) {
            Entry::Vacant(entry) => {
                entry.insert(Arc::new(chunk));
                Ok(())
            }
            Entry::Occupied(_) => Err(chunk),
        }
    }

    /// Удаляет чанк из мира и возвращает его `Arc` без копирования данных.
    /// Возвращает `None`, если чанк не загружен.
    pub fn remove_chunk(&mut self, pos: ChunkPos) -> Option<Arc<Chunk>> {
        self.chunks.remove(&pos)
    }

    /// Читает ячейку по глобальным координатам в этом мире.
    ///
    /// Возвращает `Ok(None)` для воздуха и `Ok(Some(block))` для занятой ячейки.
    /// Если чанк не загружен, возвращает [`ChunkNotLoaded`] с его координатами.
    pub fn get_block(&self, pos: BlockPos) -> Result<Option<BlockState>, ChunkNotLoaded> {
        let (chunk_pos, local) = pos.split();
        let chunk = self
            .get_chunk(chunk_pos)
            .ok_or(ChunkNotLoaded { pos: chunk_pos })?;
        Ok(chunk.get(local))
    }

    /// Заменяет содержимое ячейки по глобальным координатам в этом мире.
    /// Значение `None` очищает ячейку.
    ///
    /// Если чанк не загружен, возвращает [`ChunkNotLoaded`] даже при очистке
    /// ячейки. Отсутствующий чанк не создаётся.
    pub fn set_block(
        &mut self,
        pos: BlockPos,
        block: Option<BlockState>,
    ) -> Result<(), ChunkNotLoaded> {
        let (chunk_pos, local) = pos.split();
        let chunk = self
            .get_chunk_mut(chunk_pos)
            .ok_or(ChunkNotLoaded { pos: chunk_pos })?;
        chunk.set(local, block);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{ChunkNotLoaded, VoxelWorld};
    use crate::{
        BlockPos, BlockRegistry, BlockState, BlockType, Chunk, ChunkPos, LocalBlockPos,
        LocalVoxelPos, VoxelMask,
    };
    use std::sync::Arc;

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
    fn snapshots_share_chunk_data_and_survive_edits_and_reloads() {
        let (stone, wood) = blocks();
        let mut mask = VoxelMask::EMPTY;
        mask.set_filled(LocalVoxelPos::new(1, 2, 3).unwrap(), true);
        let partial = BlockState::new(stone.block_type(), mask).unwrap();
        let block = BlockPos::new(-1, 128, 17);
        let (pos, local) = block.split();
        let mut world = VoxelWorld::new();
        let mut chunk = Chunk::new();
        chunk.set(local, Some(partial));
        assert!(world.try_insert_chunk(pos, chunk).is_ok());

        let before = world.snapshot_chunk(pos).unwrap();
        assert!(std::ptr::eq(before.as_ref(), world.get_chunk(pos).unwrap()));
        world.set_block(block, Some(wood)).unwrap();
        let after = world.snapshot_chunk(pos).unwrap();

        let removed = world.remove_chunk(pos).unwrap();
        assert!(Arc::ptr_eq(&after, &removed));
        assert!(world.snapshot_chunk(pos).is_none());
        assert!(world.try_insert_chunk(pos, Chunk::new()).is_ok());
        assert_eq!(world.get_block(block), Ok(None));
        assert_eq!(before.get(local), Some(partial));
        assert_eq!(after.get(local), Some(wood));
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

    #[test]
    fn global_edits_preserve_neighbors_within_and_across_chunks() {
        let (stone, wood) = blocks();
        let single_voxel = |id, x| {
            let mut mask = VoxelMask::EMPTY;
            mask.set_filled(LocalVoxelPos::new(x, 1, 2).unwrap(), true);
            BlockState::new(id, mask).unwrap()
        };
        // Воксели соприкасаются на общей грани чанков при X = 0.
        let left = single_voxel(stone.block_type(), 3);
        let right = single_voxel(wood.block_type(), 0);
        let left_pos = BlockPos::new(-1, 133, 19);
        let right_pos = BlockPos::new(0, 133, 19);
        let left_chunk = ChunkPos::new(-1, 8, 1).unwrap();
        let right_chunk = ChunkPos::new(0, 8, 1).unwrap();

        let mut chunk = Chunk::new();
        chunk.set(LocalBlockPos::new(14, 5, 3).unwrap(), Some(wood));
        let mut world = VoxelWorld::new();
        assert!(world.try_insert_chunk(left_chunk, chunk).is_ok());
        assert!(world.try_insert_chunk(right_chunk, Chunk::new()).is_ok());

        world.set_block(left_pos, Some(left)).unwrap();
        world.set_block(right_pos, Some(right)).unwrap();
        let left_local = LocalBlockPos::new(15, 5, 3).unwrap();
        let right_local = LocalBlockPos::new(0, 5, 3).unwrap();
        assert_eq!(
            world.get_chunk(left_chunk).unwrap().get(left_local),
            Some(left)
        );
        assert_eq!(
            world.get_chunk(right_chunk).unwrap().get(right_local),
            Some(right)
        );
        assert_eq!(world.get_block(left_pos), Ok(Some(left)));

        world.set_block(left_pos, None).unwrap();
        assert_eq!(world.get_block(left_pos), Ok(None));
        assert_eq!(world.get_block(right_pos), Ok(Some(right)));
        assert_eq!(world.get_block(BlockPos::new(-2, 133, 19)), Ok(Some(wood)));
    }

    #[test]
    fn unloaded_chunks_reject_reads_and_writes_including_clears() {
        let (stone, _) = blocks();
        let pos = BlockPos::new(33, -1, -17);
        let chunk_pos = ChunkPos::new(2, -1, -2).unwrap();
        let missing = ChunkNotLoaded { pos: chunk_pos };
        let mut world = VoxelWorld::new();

        assert_eq!(world.get_block(pos), Err(missing));
        assert_eq!(world.set_block(pos, Some(stone)), Err(missing));
        assert!(world.try_insert_chunk(chunk_pos, Chunk::new()).is_ok());
        assert_eq!(world.get_block(pos), Ok(None));
        world.set_block(pos, Some(stone)).unwrap();

        world.remove_chunk(chunk_pos).unwrap();
        assert_eq!(world.get_block(pos), Err(missing));
        assert_eq!(world.set_block(pos, None), Err(missing));
        assert!(world.get_chunk(chunk_pos).is_none());
    }
}
