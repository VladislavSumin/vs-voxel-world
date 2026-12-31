use crate::load_anchor::{ChunkColumn, ChunkLoadAnchor};
use bevy::{
    platform::collections::HashMap,
    prelude::{Message, Resource},
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};
use std::cmp::Reverse;
use vs_world::{Chunk, ChunkPos, VoxelWorld, VoxelWorlds, WorldId};
use vs_worldgen::TerrainGenerator;

// На старте отправляем в пул квадрат 3 × 3 вокруг якоря.
const MAX_IN_FLIGHT: usize = 9;

/// Порядок слоёв совпадает с `ChunkColumn`. Уже загруженному слою соответствует `None`.
type GeneratedColumn = [Option<Chunk>; 2];

/// Очередь загрузки чанков вокруг одного постоянного якоря.
/// Очередь создаёт и обновляет [`ChunkStreamingPlugin`](crate::ChunkStreamingPlugin).
#[derive(Resource)]
pub struct ChunkLoadQueue {
    generator: TerrainGenerator,
    target: Option<ChunkLoadAnchor>,
    pending: Vec<ChunkColumn>,
    in_flight: HashMap<(WorldId, ChunkColumn), Task<GeneratedColumn>>,
}

/// Изменения за одно обновление загрузчика. При смене мира списки
/// относятся к разным мирам, даже если координаты совпадают.
#[derive(Message)]
pub struct ChunkChanges {
    /// Мир текущего якоря.
    pub loaded_world: WorldId,
    /// Позиции добавленных в мир чанков.
    pub loaded: Vec<ChunkPos>,
    /// Мир прежнего якоря, при первом обновлении совпадает с текущим.
    pub unloaded_world: WorldId,
    /// Позиции удалённых из мира чанков.
    pub unloaded: Vec<ChunkPos>,
}

impl ChunkLoadQueue {
    /// Создаёт пустую очередь. При смене мира якоря генератор остаётся тем же.
    pub(crate) fn new(generator: TerrainGenerator) -> Self {
        Self {
            generator,
            target: None,
            pending: Vec::new(),
            in_flight: HashMap::default(),
        }
    }

    /// Возвращает `true`, когда нет ни ожидающих колонн, ни запущенных задач.
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty() && self.in_flight.is_empty()
    }

    /// Обновляет область, применяет готовые результаты и запускает следующие задачи.
    ///
    /// Вызывайте при добавлении и изменении якоря, затем до опустошения очереди. Возврат `None`
    /// означает лишь, что за этот вызов состав загруженных чанков не изменился.
    ///
    /// До вызова нужно создать пул [`AsyncComputeTaskPool`] и зарегистрировать
    /// в `worlds` мир якоря. При смене мира прежний мир тоже должен быть доступен.
    pub(crate) fn update(
        &mut self,
        anchor: ChunkLoadAnchor,
        worlds: &mut VoxelWorlds,
    ) -> Option<ChunkChanges> {
        let previous = self.target;
        let loaded_world = anchor.world();
        let unloaded_world = previous.unwrap_or(anchor).world();
        let mut unloaded = Vec::new();
        if previous != Some(anchor) {
            // До выгрузки прежней области убеждаемся, что новый мир уже создан.
            self.rebuild(anchor, &worlds[loaded_world]);
            if let Some(previous) = previous {
                unloaded = unload_outside(&mut worlds[unloaded_world], previous, anchor);
            }
        }

        // Забираем результаты до запуска новых задач. Так за вызов применяем
        // не больше MAX_IN_FLIGHT колонн независимо от скорости генерации.
        let world = &mut worlds[loaded_world];
        let loaded = self.apply_ready(anchor, world);
        self.spawn_pending(loaded_world, world);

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

    fn rebuild(&mut self, target: ChunkLoadAnchor, world: &VoxelWorld) {
        #[cfg(feature = "profile-cpu")]
        let _span = bevy::log::info_span!("rebuild_load_queue").entered();

        // Оба слоя выходят из области вместе, поэтому достаточно проверить нижний.
        // Удаление Task отменяет запрос, даже если результат уже готов к выдаче.
        self.in_flight
            .retain(|&(id, [lower, _]), _| target.contains(id, lower));

        {
            #[cfg(feature = "profile-cpu")]
            let _span = bevy::log::info_span!("collect_columns").entered();

            // В пересечении областей могут оставаться ещё не загруженные колонны.
            self.pending.clear();
            self.pending.extend(target.columns().filter(|column| {
                !self.in_flight.contains_key(&(target.world(), *column))
                    && column.iter().any(|&pos| world.get_chunk(pos).is_none())
            }));
        }
        {
            #[cfg(feature = "profile-cpu")]
            let _span = bevy::log::info_span!("sort_columns").entered();

            // Ближайшие колонны извлекаем с конца через pop().
            self.pending.sort_unstable_by_key(|&[pos, _]| {
                Reverse((target.distance_squared(pos), pos.z(), pos.x()))
            });
        }
        self.target = Some(target);
    }

    /// За один проход забираем готовые результаты, остальные задачи оставляем до следующего вызова.
    fn apply_ready(&mut self, target: ChunkLoadAnchor, world: &mut VoxelWorld) -> Vec<ChunkPos> {
        #[cfg(feature = "profile-cpu")]
        let _span = bevy::log::info_span!("apply_ready_columns").entered();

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

    fn spawn_pending(&mut self, id: WorldId, world: &VoxelWorld) {
        #[cfg(feature = "profile-cpu")]
        let _span = bevy::log::info_span!("spawn_column_tasks").entered();

        let pool = AsyncComputeTaskPool::get();
        while self.in_flight.len() < MAX_IN_FLIGHT {
            let Some((column, missing)) = self.next_request(world) else {
                break;
            };
            // Задача может пережить вызов update(), поэтому получает собственный генератор.
            let generator = self.generator.clone();
            let task = pool.spawn(async move { generate_column(generator, missing) });
            self.in_flight.insert((id, column), task);
        }
    }
}

fn generate_column(generator: TerrainGenerator, missing: [Option<ChunkPos>; 2]) -> GeneratedColumn {
    #[cfg(feature = "profile-cpu")]
    let _span = bevy::log::info_span!("generate_column").entered();

    missing.map(|layer| layer.map(|pos| generator.generate(pos)))
}

fn unload_outside(
    world: &mut VoxelWorld,
    previous: ChunkLoadAnchor,
    target: ChunkLoadAnchor,
) -> Vec<ChunkPos> {
    #[cfg(feature = "profile-cpu")]
    let _span = bevy::log::info_span!("unload_outside").entered();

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
    use super::MAX_IN_FLIGHT;
    use crate::{ChunkLoadAnchor, ChunkLoadQueue};
    use bevy::{app::TaskPoolOptions, platform::collections::HashSet};
    use std::time::{Duration, Instant};
    use vs_world::{BlockRegistry, BlockType, Chunk, ChunkPos, VoxelWorld, VoxelWorlds, WorldId};
    use vs_worldgen::{HeightField, TerrainGenerator};

    const WORLD: WorldId = WorldId::new(1).unwrap();

    fn generator() -> TerrainGenerator {
        let registry = BlockRegistry::new(vec![
            BlockType { key: "test:rock" },
            BlockType { key: "test:sand" },
        ])
        .unwrap();
        TerrainGenerator {
            ground: registry.id("test:sand").unwrap(),
            height_field: HeightField { seed: -7 },
        }
    }

    #[test]
    fn queue_prioritizes_missing_layers_by_distance_then_z_and_x() {
        let center = ChunkPos::new(-1, 12, -1).unwrap();
        let target = ChunkLoadAnchor::around(WORLD, center, 3);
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
        let mut queue = ChunkLoadQueue::new(generator());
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
        let center = ChunkPos::new(0, 0, 0).unwrap();
        let start = ChunkLoadAnchor::around(WORLD, center, 2);
        let world = VoxelWorld::new();
        let mut queue = ChunkLoadQueue::new(generator());
        queue.rebuild(start, &world);
        queue.spawn_pending(WORLD, &world);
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
                queue.in_flight.contains_key(&(WORLD, column)),
                retained.contains(&column)
            );
            assert_eq!(queue.pending.contains(&column), !retained.contains(&column));
        }
        queue.spawn_pending(WORLD, &world);
        assert_eq!(queue.in_flight.len(), MAX_IN_FLIGHT);

        let other = ChunkLoadAnchor::around(WorldId::new(2).unwrap(), center, 2);
        queue.rebuild(other, &world);
        assert!(queue.in_flight.is_empty());
        assert_eq!(queue.pending.len(), other.columns().count());
    }

    /// Останавливаемся после отправки задач, до первого опроса их результатов.
    fn start_loading(
        anchor: ChunkLoadAnchor,
        generator: TerrainGenerator,
    ) -> (ChunkLoadQueue, VoxelWorlds) {
        TaskPoolOptions::default().create_default_pools();
        let mut worlds = VoxelWorlds::new();
        assert!(worlds.try_insert(WORLD, VoxelWorld::new()).is_ok());
        let mut queue = ChunkLoadQueue::new(generator);
        assert!(queue.update(anchor, &mut worlds).is_none());
        assert!(!queue.is_empty());
        (queue, worlds)
    }

    fn finish_loading(
        queue: &mut ChunkLoadQueue,
        anchor: ChunkLoadAnchor,
        worlds: &mut VoxelWorlds,
    ) -> Vec<ChunkPos> {
        let start = Instant::now();
        let mut loaded = Vec::new();
        while !queue.is_empty() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "Chunk loading timed out"
            );
            if let Some(changes) = queue.update(anchor, worlds) {
                assert_eq!(changes.loaded_world, WORLD);
                assert!(changes.unloaded.is_empty());
                loaded.extend(changes.loaded);
            }
            std::thread::yield_now();
        }
        loaded
    }

    #[test]
    fn background_generation_uses_the_supplied_seed_and_ground() {
        let generator = generator();
        let anchor = ChunkLoadAnchor::around(WORLD, ChunkPos::new(1, 0, -1).unwrap(), 0);
        let (mut queue, mut worlds) = start_loading(anchor, generator.clone());
        finish_loading(&mut queue, anchor, &mut worlds);

        let world = &worlds[WORLD];
        for pos in anchor.positions() {
            let expected = generator.generate(pos);
            let actual = world.get_chunk(pos).unwrap();
            assert!(actual.iter_blocks().eq(expected.iter_blocks()), "{pos:?}");
        }
    }

    #[test]
    fn teleport_discards_unapplied_results_and_loads_only_the_destination() {
        let start = ChunkLoadAnchor::around(WORLD, ChunkPos::new(0, 0, 0).unwrap(), 2);
        let (mut queue, mut worlds) = start_loading(start, generator());
        let destination = start.with_center(ChunkPos::new(-12, 0, 3).unwrap());
        let loaded = finish_loading(&mut queue, destination, &mut worlds);

        let world = &worlds[WORLD];
        assert!(start.positions().all(|pos| world.get_chunk(pos).is_none()));
        assert_eq!(loaded.len(), destination.positions().count());
        for pos in destination.positions() {
            assert!(loaded.contains(&pos));
            assert!(world.get_chunk(pos).is_some());
        }
    }

    #[test]
    fn generation_preserves_a_chunk_inserted_before_the_result_is_applied() {
        let lower = ChunkPos::new(0, 7, 0).unwrap();
        let upper = ChunkPos::new(0, 8, 0).unwrap();
        let anchor = ChunkLoadAnchor::around(WORLD, lower, 0);
        let (mut queue, mut worlds) = start_loading(anchor, generator());
        assert!(worlds[WORLD].try_insert_chunk(lower, Chunk::new()).is_ok());

        let loaded = finish_loading(&mut queue, anchor, &mut worlds);
        assert_eq!(loaded, [upper]);
        let world = &worlds[WORLD];
        let inserted = world.get_chunk(lower).unwrap();
        assert!(inserted.iter_blocks().next().is_none());
        assert!(world.get_chunk(upper).is_some());
    }
}
