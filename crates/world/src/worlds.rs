use crate::VoxelWorld;
use foldhash::HashMap;
use std::collections::hash_map::Entry;
use std::num::NonZeroU32;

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
/// let moon = worlds.get_mut(moon_id).unwrap();
/// assert!(moon.try_insert_chunk(pos, Chunk::new()).is_ok());
/// assert!(moon.get_chunk(pos).is_some());
///
/// // На Земле чанк с теми же координатами ещё не загружен.
/// let earth = worlds.get(earth_id).unwrap();
/// assert!(earth.get_chunk(pos).is_none());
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

#[cfg(test)]
mod tests {
    use super::{VoxelWorlds, WorldId};
    use crate::{BlockPos, BlockRegistry, BlockState, BlockType, Chunk, ChunkPos, VoxelWorld};

    fn world_with_chunk(pos: ChunkPos) -> VoxelWorld {
        let mut world = VoxelWorld::new();
        assert!(world.try_insert_chunk(pos, Chunk::new()).is_ok());
        world
    }

    #[test]
    fn editing_and_removing_a_world_preserves_the_same_chunk_in_another_world() {
        let registry = BlockRegistry::new(vec![BlockType { key: "vs:stone" }]).unwrap();
        let stone = BlockState::full(registry.id("vs:stone").unwrap());
        let (pos, cell) = BlockPos::new(0, 128, 0).split();
        let earth_id = WorldId::new(1).unwrap();
        let moon_id = WorldId::new(2).unwrap();
        let mut worlds = VoxelWorlds::new();
        assert!(worlds.try_insert(earth_id, world_with_chunk(pos)).is_ok());
        assert!(worlds.try_insert(moon_id, world_with_chunk(pos)).is_ok());

        let moon = worlds.get_mut(moon_id).unwrap();
        moon.get_chunk_mut(pos).unwrap().set(cell, Some(stone));
        let removed = worlds.remove(moon_id).unwrap();
        assert_eq!(removed.get_chunk(pos).unwrap().get(cell), Some(stone));
        assert!(worlds.get(moon_id).is_none());
        assert!(worlds.get_mut(moon_id).is_none());

        let earth = worlds.get(earth_id).unwrap();
        assert_eq!(earth.get_chunk(pos).unwrap().get(cell), None);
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
        let loaded = worlds.get(id).unwrap();
        assert!(loaded.get_chunk(original).is_some());
        assert!(loaded.get_chunk(incoming).is_none());
        assert!(rejected.get_chunk(incoming).is_some());
        assert!(rejected.get_chunk(original).is_none());
    }
}
