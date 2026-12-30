use super::{
    BlockTypes, DEMO_HEIGHT_FIELD, DEMO_WORLD_ID, LoadedWorlds, STONE,
    load_anchor::{ChunkColumn, ChunkLoadAnchor},
};
use bevy::{
    platform::collections::HashMap,
    prelude::{Changed, Query, Res, ResMut, Resource, Single},
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};
use std::cmp::Reverse;
use vs_world::{BlockTypeId, Chunk, ChunkPos, VoxelWorld, WorldId};
use vs_worldgen::TerrainGenerator;

// На старте отправляем в пул квадрат 3 × 3 вокруг якоря.
const MAX_IN_FLIGHT: usize = 9;

/// Порядок слоёв совпадает с `ChunkColumn`. Уже загруженному слою соответствует `None`.
type GeneratedColumn = [Option<Chunk>; 2];

/// Очередь одного постоянного якоря. Все колонны относятся к миру из `target`.
#[derive(Resource, Default)]
pub(super) struct ChunkLoadQueue {
    target: Option<ChunkLoadAnchor>,
    pending: Vec<ChunkColumn>,
    in_flight: HashMap<(WorldId, ChunkColumn), Task<GeneratedColumn>>,
}

impl ChunkLoadQueue {
    pub(super) fn is_empty(&self) -> bool {
        self.pending.is_empty() && self.in_flight.is_empty()
    }

    fn rebuild(&mut self, target: ChunkLoadAnchor, world: &VoxelWorld) {
        // Оба слоя выходят из области вместе, поэтому достаточно проверить нижний.
        // Удаление Task отменяет запрос, даже если результат уже готов к выдаче.
        self.in_flight
            .retain(|&(id, [lower, _]), _| target.contains(id, lower));

        // В пересечении областей могут оставаться ещё не загруженные колонны.
        self.pending.clear();
        self.pending.extend(target.columns().filter(|column| {
            !self.in_flight.contains_key(&(target.world(), *column))
                && column.iter().any(|&pos| world.get_chunk(pos).is_none())
        }));
        // Ближайшие колонны извлекаем с конца через pop().
        self.pending.sort_unstable_by_key(|&[pos, _]| {
            Reverse((target.distance_squared(pos), pos.z(), pos.x()))
        });
        self.target = Some(target);
    }

    /// За один проход забираем готовые результаты, остальные задачи оставляем до следующего кадра.
    fn apply_ready(&mut self, target: ChunkLoadAnchor, world: &mut VoxelWorld) -> Vec<ChunkPos> {
        let mut loaded = Vec::new();
        self.in_flight.retain(|&(id, column), task| {
            let Some(chunks) = check_ready(task) else {
                return true;
            };
            for (pos, chunk) in column.into_iter().zip(chunks) {
                // За время генерации позицию мог занять другой чанк.
                if let Some(chunk) = chunk
                    && target.contains(id, pos)
                    && world.try_insert_chunk(pos, chunk).is_ok()
                {
                    loaded.push(pos);
                }
            }
            // Готовый результат можно забрать только один раз.
            false
        });
        loaded
    }

    /// Возвращаем полную колонну для ключа задачи и только недостающие слои для генератора.
    fn next_request(&mut self, world: &VoxelWorld) -> Option<(ChunkColumn, [Option<ChunkPos>; 2])> {
        while let Some(column) = self.pending.pop() {
            let missing = column.map(|pos| world.get_chunk(pos).is_none().then_some(pos));
            if missing.iter().any(Option::is_some) {
                return Some((column, missing));
            }
        }
        None
    }

    fn spawn_pending(&mut self, id: WorldId, world: &VoxelWorld, ground: BlockTypeId) {
        let pool = AsyncComputeTaskPool::get();
        while self.in_flight.len() < MAX_IN_FLIGHT {
            let Some((column, missing)) = self.next_request(world) else {
                break;
            };
            let generator = TerrainGenerator {
                ground,
                height_field: DEMO_HEIGHT_FIELD,
            };
            let task = pool.spawn(async move { generate_column(generator, missing) });
            self.in_flight.insert((id, column), task);
        }
    }
}

fn generate_column(generator: TerrainGenerator, missing: [Option<ChunkPos>; 2]) -> GeneratedColumn {
    missing.map(|layer| layer.map(|pos| generator.generate(pos)))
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

    // Забираем результаты до запуска новых задач. Так за кадр применяем
    // не больше MAX_IN_FLIGHT колонн независимо от скорости генерации.
    let world = worlds
        .get_mut(loaded_world)
        .unwrap_or_else(|| panic!("Missing world {loaded_world:?}"));
    let loaded = queue.apply_ready(target, world);
    let ground = blocks.id(STONE.key).expect("Missing demo stone block");
    queue.spawn_pending(loaded_world, world, ground);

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

#[cfg(test)]
mod tests {
    use super::{
        ChunkLoadAnchor, ChunkLoadQueue, ChunkPos, MAX_IN_FLIGHT, STONE, VoxelWorld, WorldId,
    };
    use bevy::{app::TaskPoolOptions, platform::collections::HashSet};
    use vs_world::{BlockRegistry, Chunk};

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
        let mut requests = Vec::new();
        while let Some((_, layers)) = queue.next_request(&world) {
            requests.extend(layers.into_iter().flatten());
        }
        assert_eq!(requests, missing);
        assert!(queue.is_empty());
    }

    #[test]
    fn rebuilding_preserves_only_tasks_in_the_overlap_without_queuing_them_twice() {
        TaskPoolOptions::default().create_default_pools();
        let ground = BlockRegistry::new(vec![STONE])
            .unwrap()
            .id(STONE.key)
            .unwrap();
        let id = WorldId::new(1).unwrap();
        let center = ChunkPos::new(0, 0, 0).unwrap();
        let start = ChunkLoadAnchor::around(id, center, 2);
        let world = VoxelWorld::new();
        let mut queue = ChunkLoadQueue::default();
        queue.rebuild(start, &world);
        queue.spawn_pending(id, &world, ground);
        assert_eq!(queue.in_flight.len(), MAX_IN_FLIGHT);
        let mut retained: HashSet<_> = queue.in_flight.keys().map(|&(_, column)| column).collect();
        assert!(retained.iter().any(|[pos, _]| pos.x() == 0 && pos.z() == 0));

        // До опроса задач сдвигаем область с X = −2..=2 на X = 0..=4.
        let shifted = start.with_center(ChunkPos::new(2, 0, 0).unwrap());
        queue.rebuild(shifted, &world);
        retained.retain(|[lower, _]| lower.x() >= 0);
        assert_eq!(queue.in_flight.len(), retained.len());
        assert_eq!(
            queue.pending.len(),
            shifted.columns().count() - retained.len()
        );
        for column in shifted.columns() {
            assert_eq!(
                queue.in_flight.contains_key(&(id, column)),
                retained.contains(&column)
            );
            assert_eq!(queue.pending.contains(&column), !retained.contains(&column));
        }
        queue.spawn_pending(id, &world, ground);
        assert_eq!(queue.in_flight.len(), MAX_IN_FLIGHT);

        let other = ChunkLoadAnchor::around(WorldId::new(2).unwrap(), center, 2);
        queue.rebuild(other, &world);
        assert!(queue.in_flight.is_empty());
        assert_eq!(queue.pending.len(), other.columns().count());
    }
}
