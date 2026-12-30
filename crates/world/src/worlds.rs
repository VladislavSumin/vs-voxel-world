use crate::VoxelWorld;
use foldhash::HashMap;
use std::collections::hash_map::Entry;
use std::num::NonZeroU32;
use std::ops::{Index, IndexMut};

/// Идентификатор игрового мира в пределах одной игры.
///
/// Вызывающий код назначает ID и сохраняет его при повторной загрузке мира.
/// Ноль зарезервирован для `None`, поэтому `WorldId` и `Option<WorldId>` занимают по 4 байта.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WorldId(NonZeroU32);

impl WorldId {
    /// Возвращает `None` для нуля.
    pub const fn new(value: u32) -> Option<Self> {
        match NonZeroU32::new(value) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }

    /// Возвращает числовое значение идентификатора.
    pub const fn get(self) -> u32 {
        self.0.get()
    }
}

/// Загруженные игровые миры. В каждом [мире](VoxelWorld) своя сетка чанков.
///
/// Если мир должен быть загружен, обращайтесь к нему через `worlds[id]`.
/// При отсутствии мира индексация вызывает панику с его ID. Если мир может
/// отсутствовать, используйте [`get`](Self::get) или [`get_mut`](Self::get_mut).
///
/// ```
/// use vs_world::{Chunk, ChunkPos, VoxelWorld, VoxelWorlds, WorldId};
///
/// let mut worlds = VoxelWorlds::new();
/// let earth_id = WorldId::new(1).unwrap();
/// let moon_id = WorldId::new(2).unwrap();
/// assert!(worlds.try_insert(earth_id, VoxelWorld::new()).is_ok());
/// assert!(worlds.try_insert(moon_id, VoxelWorld::new()).is_ok());
///
/// let pos = ChunkPos::new(0, 8, 0).unwrap();
/// let moon = &mut worlds[moon_id];
/// assert!(moon.try_insert_chunk(pos, Chunk::new()).is_ok());
/// assert!(moon.get_chunk(pos).is_some());
///
/// // На Земле чанк с теми же координатами ещё не загружен.
/// assert!(worlds[earth_id].get_chunk(pos).is_none());
/// ```
#[derive(Default)]
pub struct VoxelWorlds {
    worlds: HashMap<WorldId, VoxelWorld>,
}

impl VoxelWorlds {
    /// Создаёт пустое хранилище миров.
    pub fn new() -> Self {
        Self::default()
    }

    /// Возвращает ссылку на мир или `None`, если он не загружен.
    pub fn get(&self, id: WorldId) -> Option<&VoxelWorld> {
        self.worlds.get(&id)
    }

    /// Возвращает изменяемую ссылку на мир. Отсутствующий мир не создаётся.
    pub fn get_mut(&mut self, id: WorldId) -> Option<&mut VoxelWorld> {
        self.worlds.get_mut(&id)
    }

    /// Добавляет мир, если его ID свободен.
    ///
    /// Если ID занят, оставляет загруженный мир без изменений
    /// и возвращает переданный мир в `Err`.
    pub fn try_insert(&mut self, id: WorldId, world: VoxelWorld) -> Result<(), VoxelWorld> {
        match self.worlds.entry(id) {
            Entry::Vacant(entry) => {
                entry.insert(world);
                Ok(())
            }
            Entry::Occupied(_) => Err(world),
        }
    }

    /// Извлекает мир вместе со всеми его чанками и освобождает ID в хранилище.
    /// Возвращает `None`, если мир не загружен.
    pub fn remove(&mut self, id: WorldId) -> Option<VoxelWorld> {
        self.worlds.remove(&id)
    }
}

impl Index<WorldId> for VoxelWorlds {
    type Output = VoxelWorld;

    fn index(&self, id: WorldId) -> &Self::Output {
        match self.get(id) {
            Some(world) => world,
            None => panic!("Missing world {id:?}"),
        }
    }
}

impl IndexMut<WorldId> for VoxelWorlds {
    fn index_mut(&mut self, id: WorldId) -> &mut Self::Output {
        match self.get_mut(id) {
            Some(world) => world,
            None => panic!("Missing world {id:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{VoxelWorlds, WorldId};
    use crate::{
        BlockPos, BlockRegistry, BlockState, BlockType, Chunk, ChunkNotLoaded, ChunkPos, VoxelWorld,
    };
    use std::sync::Arc;

    fn world_with_chunk(pos: ChunkPos) -> VoxelWorld {
        let mut world = VoxelWorld::new();
        assert!(world.try_insert_chunk(pos, Chunk::new()).is_ok());
        world
    }

    #[test]
    fn edits_and_chunk_unloads_are_isolated_between_worlds() {
        let registry = BlockRegistry::new(vec![
            BlockType { key: "vs:stone" },
            BlockType { key: "vs:wood" },
        ])
        .unwrap();
        let wood = BlockState::full(registry.id("vs:wood").unwrap());
        let stone = BlockState::full(registry.id("vs:stone").unwrap());
        let pos = BlockPos::new(0, 128, 0);
        let (chunk_pos, _) = pos.split();
        let earth_id = WorldId::new(1).unwrap();
        let moon_id = WorldId::new(2).unwrap();
        let mut worlds = VoxelWorlds::new();
        for id in [earth_id, moon_id] {
            assert!(worlds.try_insert(id, world_with_chunk(chunk_pos)).is_ok());
        }

        let read_both = |worlds: &VoxelWorlds| {
            (
                worlds[earth_id].get_block(pos),
                worlds[moon_id].get_block(pos),
            )
        };
        assert_eq!(read_both(&worlds), (Ok(None), Ok(None)));

        worlds[earth_id].set_block(pos, Some(wood)).unwrap();
        assert_eq!(read_both(&worlds), (Ok(Some(wood)), Ok(None)));

        worlds[moon_id].set_block(pos, Some(stone)).unwrap();
        assert_eq!(read_both(&worlds), (Ok(Some(wood)), Ok(Some(stone))));

        let chunk = worlds[moon_id].remove_chunk(chunk_pos).unwrap();
        let missing = ChunkNotLoaded { pos: chunk_pos };
        assert_eq!(read_both(&worlds), (Ok(Some(wood)), Err(missing)));

        let chunk = Arc::into_inner(chunk).unwrap();
        assert!(worlds[moon_id].try_insert_chunk(chunk_pos, chunk).is_ok());
        assert_eq!(read_both(&worlds), (Ok(Some(wood)), Ok(Some(stone))));

        let removed = worlds.remove(moon_id).unwrap();
        assert_eq!(removed.get_block(pos), Ok(Some(stone)));
        assert!(worlds.get(moon_id).is_none());
        assert!(worlds.get_mut(moon_id).is_none());
        assert_eq!(worlds[earth_id].get_block(pos), Ok(Some(wood)));
    }

    #[test]
    fn occupied_id_preserves_the_loaded_world_and_returns_the_incoming_one() {
        let id = WorldId::new(1).unwrap();
        let original = ChunkPos::new(0, 8, 0).unwrap();
        let incoming = ChunkPos::new(1, 8, 0).unwrap();
        let mut worlds = VoxelWorlds::new();
        assert!(worlds.try_insert(id, world_with_chunk(original)).is_ok());

        let rejected = worlds
            .try_insert(id, world_with_chunk(incoming))
            .unwrap_err();
        let loaded = &worlds[id];
        assert!(loaded.get_chunk(original).is_some());
        assert!(loaded.get_chunk(incoming).is_none());
        assert!(rejected.get_chunk(incoming).is_some());
        assert!(rejected.get_chunk(original).is_none());
    }
}
