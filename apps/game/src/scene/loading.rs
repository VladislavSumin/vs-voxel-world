use super::{
    BlockTypes, DEMO_HEIGHT_FIELD, DEMO_WORLD_ID, LoadedWorlds, STONE, load_anchor::ChunkLoadAnchor,
};
use bevy::prelude::{Changed, Query, Res, ResMut, Resource, Single};
use std::cmp::Reverse;
use vs_world::{Chunk, ChunkPos, VoxelWorld, WorldId};
use vs_worldgen::TerrainGenerator;

// Первая порция покрывает квадрат 3 × 3 вокруг якоря.
const COLUMNS_PER_FRAME: usize = 9;

/// Очередь одного постоянного якоря. Все колонны относятся к миру из `target`.
#[derive(Resource, Default)]
pub(super) struct ChunkLoadQueue {
    target: Option<ChunkLoadAnchor>,
    pending: Vec<[ChunkPos; 2]>,
}

impl ChunkLoadQueue {
    pub(super) fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    fn rebuild(&mut self, target: ChunkLoadAnchor, world: &VoxelWorld) {
        // В пересечении областей могут оставаться ещё не загруженные колонны.
        self.pending.clear();
        self.pending.extend(
            target
                .columns()
                .filter(|column| column.iter().any(|&pos| world.get_chunk(pos).is_none())),
        );
        // Ближайшие колонны извлекаем с конца через pop().
        self.pending.sort_unstable_by_key(|&[pos, _]| {
            Reverse((target.distance_squared(pos), pos.z(), pos.x()))
        });
        self.target = Some(target);
    }

    fn take_batch(&mut self, world: &VoxelWorld) -> Vec<ChunkPos> {
        let mut positions = Vec::with_capacity(COLUMNS_PER_FRAME * 2);
        for _ in 0..COLUMNS_PER_FRAME {
            let Some(column) = self.pending.pop() else {
                break;
            };
            // В колонне один слой уже может быть загружен.
            positions.extend(
                column
                    .into_iter()
                    .filter(|&pos| world.get_chunk(pos).is_none()),
            );
        }
        positions
    }
}

/// Фактические изменения за кадр. При смене якоря списки могут относиться к разным мирам.
pub(super) struct ChunkChanges {
    pub(super) loaded_world: WorldId,
    pub(super) loaded: Vec<ChunkPos>,
    pub(super) unloaded_world: WorldId,
    pub(super) unloaded: Vec<ChunkPos>,
}

pub(super) fn setup_demo_world(mut worlds: ResMut<LoadedWorlds>) {
    assert!(
        worlds.try_insert(DEMO_WORLD_ID, VoxelWorld::new()).is_ok(),
        "Duplicate demo world ID {DEMO_WORLD_ID:?}"
    );
}

pub(super) fn chunk_loading_needed(
    changed: Query<(), Changed<ChunkLoadAnchor>>,
    queue: Res<ChunkLoadQueue>,
) -> bool {
    !queue.is_empty() || !changed.is_empty()
}

pub(super) fn sync_world_chunks(
    anchor: Single<&ChunkLoadAnchor>,
    mut queue: ResMut<ChunkLoadQueue>,
    blocks: Res<BlockTypes>,
    mut worlds: ResMut<LoadedWorlds>,
) -> Option<ChunkChanges> {
    let target = *anchor.into_inner();
    let previous = queue.target;
    let loaded_world = target.world();
    let unloaded_world = previous.unwrap_or(target).world();
    let mut unloaded = Vec::new();
    if previous != Some(target) {
        // До выгрузки прежней области убеждаемся, что новый мир уже создан.
        let world = worlds
            .get(loaded_world)
            .unwrap_or_else(|| panic!("Missing world {loaded_world:?}"));
        queue.rebuild(target, world);
        if let Some(previous) = previous {
            let world = worlds
                .get_mut(unloaded_world)
                .unwrap_or_else(|| panic!("Missing world {unloaded_world:?}"));
            unloaded = unload_outside(world, previous, target);
        }
    }

    let mut loaded = Vec::new();
    if !queue.is_empty() {
        let world = worlds
            .get_mut(loaded_world)
            .unwrap_or_else(|| panic!("Missing world {loaded_world:?}"));
        let positions = queue.take_batch(world);
        let generator = TerrainGenerator {
            ground: blocks.id(STONE.key).expect("Missing demo stone block"),
            height_field: DEMO_HEIGHT_FIELD,
        };
        let chunks = generate_chunks(&generator, &positions);
        loaded = apply_generated_chunks(world, loaded_world, chunks);
    }

    if loaded.is_empty() && unloaded.is_empty() {
        return None;
    }
    Some(ChunkChanges {
        loaded_world,
        loaded,
        unloaded_world,
        unloaded,
    })
}

fn unload_outside(
    world: &mut VoxelWorld,
    previous: ChunkLoadAnchor,
    target: ChunkLoadAnchor,
) -> Vec<ChunkPos> {
    let mut unloaded = Vec::new();
    for pos in previous.positions_outside(target) {
        // Чанк мог остаться в очереди до смены якоря и так и не попасть в мир.
        if world.remove_chunk(pos).is_some() {
            unloaded.push(pos);
        }
    }
    unloaded
}

fn generate_chunks(generator: &TerrainGenerator, positions: &[ChunkPos]) -> Vec<(ChunkPos, Chunk)> {
    positions
        .iter()
        .map(|&pos| (pos, generator.generate(pos)))
        .collect()
}

fn apply_generated_chunks(
    world: &mut VoxelWorld,
    world_id: WorldId,
    chunks: Vec<(ChunkPos, Chunk)>,
) -> Vec<ChunkPos> {
    let mut loaded = Vec::with_capacity(chunks.len());
    for (pos, chunk) in chunks {
        assert!(
            world.try_insert_chunk(pos, chunk).is_ok(),
            "Duplicate chunk at {pos:?} in {world_id:?}"
        );
        loaded.push(pos);
    }
    loaded
}

#[cfg(test)]
mod tests {
    use super::{ChunkLoadAnchor, ChunkLoadQueue, ChunkPos, VoxelWorld, WorldId};
    use vs_world::Chunk;

    #[test]
    fn queue_prioritizes_missing_layers_by_distance_then_z_and_x() {
        let center = ChunkPos::new(-1, 12, -1).unwrap();
        let target = ChunkLoadAnchor::around(WorldId::new(1).unwrap(), center, 3);
        // В центре отсутствует только верхний слой. После равноудалённых соседей
        // колонна со смещением (2, 2) должна опередить колонну со смещением (0, −3).
        let missing = [
            [-1, 8, -1],
            [-1, 7, -2],
            [-2, 8, -1],
            [0, 7, -1],
            [1, 7, 1],
            [1, 8, 1],
            [-1, 7, -4],
        ]
        .map(|[x, y, z]| ChunkPos::new(x, y, z).unwrap());
        let mut world = VoxelWorld::new();
        for pos in target.positions() {
            if !missing.contains(&pos) {
                assert!(world.try_insert_chunk(pos, Chunk::new()).is_ok());
            }
        }
        let mut queue = ChunkLoadQueue::default();
        queue.rebuild(target, &world);
        assert_eq!(queue.take_batch(&world), missing);
        assert!(queue.is_empty());
    }
}
