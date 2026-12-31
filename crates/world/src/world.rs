mod chunk_presence;

use crate::{BlockPos, BlockState, Chunk, ChunkPos};
use chunk_presence::ChunkPresence;
use foldhash::HashMap;
use std::collections::hash_map::Entry;
use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use thiserror::Error;

/// Содержимое ячейки недоступно, поскольку её чанк не загружен.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("Chunk {pos:?} is not loaded")]
pub struct ChunkNotLoaded {
    /// Координаты отсутствующего чанка в выбранном мире.
    pub pos: ChunkPos,
}

/// Версия загруженного чанка, уникальная среди всех миров в пределах процесса.
///
/// Версии можно сравнивать на равенство. Даже при повторной загрузке тех же
/// данных [мир](VoxelWorld) выдаёт новую версию. В сохранения она не входит.
/// `ChunkRevision` и `Option<ChunkRevision>` занимают по 8 байт.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChunkRevision(NonZeroU64);

impl ChunkRevision {
    fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);

        // Relaxed достаточно для уникальности номера. Доступ к данным защищает заимствование мира.
        let revision = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .expect("Chunk revision counter exhausted");
        Self(NonZeroU64::new(revision).unwrap())
    }
}

struct LoadedChunk {
    chunk: Arc<Chunk>,
    revision: ChunkRevision,
}

impl LoadedChunk {
    fn edit(&mut self) -> &mut Chunk {
        self.revision = ChunkRevision::next();
        Arc::make_mut(&mut self.chunk)
    }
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
    chunks: HashMap<ChunkPos, LoadedChunk>,
    presence: ChunkPresence,
}

impl VoxelWorld {
    /// Создаёт мир без загруженных чанков.
    pub fn new() -> Self {
        Self::default()
    }

    /// Возвращает ссылку на чанк или `None`, если он не загружен.
    pub fn get_chunk(&self, pos: ChunkPos) -> Option<&Chunk> {
        self.chunks.get(&pos).map(|loaded| loaded.chunk.as_ref())
    }

    /// Возвращает маску загруженных чанков в группе из 64 позиций вдоль X
    /// с теми же Y и Z, что у `pos`. У загруженного чанка бит равен единице,
    /// даже если в чанке только воздух. У незагруженного чанка бит равен нулю.
    ///
    /// Начало группы `base = pos.x().div_euclid(64) * 64` всегда кратно 64.
    /// Младший бит соответствует X = `base`, старший — X = `base + 63`.
    /// Бит самой позиции имеет номер `pos.x().rem_euclid(64)`.
    ///
    /// Например, при одинаковых Y и Z запросы для X = 3 и X = 5 возвращают
    /// одну маску для `0..64`. При X = −1 группа равна `-64..0`, а бит имеет номер 63.
    pub fn loaded_x_mask(&self, pos: ChunkPos) -> u64 {
        self.presence.loaded_x_mask(pos)
    }

    /// Возвращает текущую версию чанка или `None`, если он не загружен.
    pub fn chunk_revision(&self, pos: ChunkPos) -> Option<ChunkRevision> {
        self.chunks.get(&pos).map(|loaded| loaded.revision)
    }

    /// Возвращает снимок чанка без копирования его содержимого или `None`, если чанк не загружен.
    ///
    /// Снимок сохраняет данные на момент вызова даже после правок и выгрузки чанка.
    /// Для чтения в пределах заимствования мира достаточно [`get_chunk`](Self::get_chunk).
    pub fn snapshot_chunk(&self, pos: ChunkPos) -> Option<Arc<Chunk>> {
        self.chunks
            .get(&pos)
            .map(|loaded| Arc::clone(&loaded.chunk))
    }

    /// Возвращает изменяемую ссылку на чанк. Отсутствующий чанк не создаётся.
    ///
    /// Мир выдаёт новую [версию](Self::chunk_revision) при каждом получении ссылки,
    /// даже если вызывающий код ничего не запишет. Все правки через эту ссылку
    /// разделяют одну версию. Если данные удерживает [снимок](Self::snapshot_chunk),
    /// мир копирует чанк при выдаче ссылки.
    pub fn get_chunk_mut(&mut self, pos: ChunkPos) -> Option<&mut Chunk> {
        self.chunks.get_mut(&pos).map(LoadedChunk::edit)
    }

    /// Добавляет чанк с новой [версией](Self::chunk_revision), если его координаты свободны.
    ///
    /// Если чанк уже загружен, оставляет его без изменений и возвращает
    /// переданный чанк в `Err`.
    pub fn try_insert_chunk(&mut self, pos: ChunkPos, chunk: Chunk) -> Result<(), Chunk> {
        match self.chunks.entry(pos) {
            Entry::Vacant(entry) => {
                entry.insert(LoadedChunk {
                    chunk: Arc::new(chunk),
                    revision: ChunkRevision::next(),
                });
                self.presence.insert(pos);
                Ok(())
            }
            Entry::Occupied(_) => Err(chunk),
        }
    }

    /// Удаляет чанк из мира и возвращает его `Arc` без копирования данных.
    /// Возвращает `None`, если чанк не загружен.
    pub fn remove_chunk(&mut self, pos: ChunkPos) -> Option<Arc<Chunk>> {
        let loaded = self.chunks.remove(&pos)?;
        self.presence.remove(pos);
        Some(loaded.chunk)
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
    /// Значение `None` очищает ячейку. Повторная запись того же состояния
    /// сохраняет [версию](Self::chunk_revision) чанка и не копирует его данные.
    ///
    /// Если чанк не загружен, возвращает [`ChunkNotLoaded`] даже при очистке
    /// ячейки. Отсутствующий чанк не создаётся.
    pub fn set_block(
        &mut self,
        pos: BlockPos,
        block: Option<BlockState>,
    ) -> Result<(), ChunkNotLoaded> {
        let (chunk_pos, local) = pos.split();
        let loaded = self
            .chunks
            .get_mut(&chunk_pos)
            .ok_or(ChunkNotLoaded { pos: chunk_pos })?;
        if loaded.chunk.get(local) != block {
            loaded.edit().set(local, block);
        }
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
    use foldhash::HashSet;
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
    fn loaded_x_masks_follow_chunk_membership_across_group_boundaries() {
        let mut world = VoxelWorld::new();
        let pos = |x| ChunkPos::new(x, 7, -1).unwrap();
        for x in [-64, -1, 3, 5, 64] {
            assert!(world.try_insert_chunk(pos(x), Chunk::new()).is_ok());
        }
        assert_eq!(world.loaded_x_mask(pos(-1)), 1 | (1 << 63));
        assert_eq!(world.loaded_x_mask(pos(3)), (1 << 3) | (1 << 5));
        assert_eq!(world.loaded_x_mask(pos(63)), world.loaded_x_mask(pos(5)));
        assert_eq!(world.loaded_x_mask(pos(64)), 1);
        assert_eq!(world.loaded_x_mask(ChunkPos::new(3, 8, -1).unwrap()), 0);
        assert_eq!(world.loaded_x_mask(ChunkPos::new(3, 7, 63).unwrap()), 0);

        world.remove_chunk(pos(3)).unwrap();
        assert!(world.remove_chunk(pos(3)).is_none());
        assert!(world.try_insert_chunk(pos(5), Chunk::new()).is_err());
        assert_eq!(world.loaded_x_mask(pos(3)), 1 << 5);
        assert!(world.try_insert_chunk(pos(3), Chunk::new()).is_ok());
        assert_eq!(world.loaded_x_mask(pos(5)), (1 << 3) | (1 << 5));
    }

    #[test]
    fn identical_edits_get_unique_revisions_across_worlds_and_reloads() {
        let (stone, wood) = blocks();
        let block = BlockPos::new(0, 128, 0);
        let (pos, _) = block.split();
        let mut revisions = HashSet::default();
        let mut load_and_edit = |world: &mut VoxelWorld| {
            assert!(world.try_insert_chunk(pos, Chunk::new()).is_ok());
            assert!(revisions.insert(world.chunk_revision(pos).unwrap()));
            for state in [Some(stone), Some(wood), None] {
                world.set_block(block, state).unwrap();
                assert!(revisions.insert(world.chunk_revision(pos).unwrap()));
            }
        };

        let mut world = VoxelWorld::new();
        load_and_edit(&mut world);
        load_and_edit(&mut VoxelWorld::new());
        world.remove_chunk(pos).unwrap();
        assert_eq!(world.chunk_revision(pos), None);
        load_and_edit(&mut world);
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

        let lower_revision = world.chunk_revision(lower).unwrap();
        let upper_revision = world.chunk_revision(upper).unwrap();
        // Уже выдача изменяемой ссылки меняет версию, даже без записи.
        assert!(world.get_chunk_mut(upper).is_some());
        assert_ne!(world.chunk_revision(upper).unwrap(), upper_revision);
        world.get_chunk_mut(upper).unwrap().set(cell, Some(wood));
        let removed = world.remove_chunk(upper).unwrap();
        assert_eq!(removed.get(cell), Some(wood));
        assert!(world.get_chunk(upper).is_none());
        assert!(world.remove_chunk(upper).is_none());
        assert_eq!(world.get_chunk(lower).unwrap().get(cell), Some(stone));
        assert_eq!(world.chunk_revision(lower), Some(lower_revision));
    }

    #[test]
    fn snapshots_share_chunk_data_and_survive_edits_and_reloads() {
        let (stone, _) = blocks();
        let mut mask = VoxelMask::EMPTY;
        mask.set_filled(LocalVoxelPos::new(1, 2, 3).unwrap(), true);
        let partial = BlockState::new(stone.block_type(), mask).unwrap();
        let block = BlockPos::new(-1, 128, 17);
        let (pos, local) = block.split();
        let mut world = VoxelWorld::new();
        let mut chunk = Chunk::new();
        chunk.set(local, Some(partial));
        assert!(world.try_insert_chunk(pos, chunk).is_ok());

        let revision = world.chunk_revision(pos).unwrap();
        let before = world.snapshot_chunk(pos).unwrap();
        world.set_block(block, Some(partial)).unwrap();
        assert_eq!(world.chunk_revision(pos), Some(revision));
        assert!(std::ptr::eq(before.as_ref(), world.get_chunk(pos).unwrap()));

        // Меняется только маска заполненности, тип блока остаётся прежним.
        world.set_block(block, Some(stone)).unwrap();
        assert_ne!(world.chunk_revision(pos).unwrap(), revision);
        let after = world.snapshot_chunk(pos).unwrap();

        let removed = world.remove_chunk(pos).unwrap();
        assert!(Arc::ptr_eq(&after, &removed));
        assert!(world.snapshot_chunk(pos).is_none());
        assert!(world.try_insert_chunk(pos, Chunk::new()).is_ok());
        assert_eq!(world.get_block(block), Ok(None));
        assert_eq!(before.get(local), Some(partial));
        assert_eq!(after.get(local), Some(stone));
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
        let revision = world.chunk_revision(pos).unwrap();

        let mut incoming = Chunk::new();
        incoming.set(cell, Some(wood));
        let rejected = world.try_insert_chunk(pos, incoming).unwrap_err();
        assert_eq!(rejected.get(cell), Some(wood));
        assert_eq!(world.get_chunk(pos).unwrap().get(cell), Some(stone));
        assert_eq!(world.chunk_revision(pos), Some(revision));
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
