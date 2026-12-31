mod pending_columns;

use crate::load_anchor::{ChunkColumn, ChunkLoadAnchor};
use bevy::{
    platform::collections::HashMap,
    prelude::{Message, Resource},
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};
use pending_columns::PendingColumns;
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
    pending: PendingColumns,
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
            pending: PendingColumns::default(),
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
        profiling::scope!("rebuild_load_queue");

        // Оба слоя выходят из области вместе, поэтому достаточно проверить нижний.
        // Удаление Task отменяет запрос, даже если результат уже готов к выдаче.
        self.in_flight
            .retain(|&(id, [lower, _]), _| target.contains(id, lower));

        self.pending.rebuild(
            target,
            world,
            self.in_flight.keys().map(|&(_, column)| column),
        );
        self.target = Some(target);
    }

    /// За один проход забираем готовые результаты, остальные задачи оставляем до следующего вызова.
    fn apply_ready(&mut self, target: ChunkLoadAnchor, world: &mut VoxelWorld) -> Vec<ChunkPos> {
        profiling::scope!("apply_ready_columns");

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
        let target = self.target?;
        while let Some(column) = self.pending.pop(target, world) {
            let missing = column.map(|pos| world.get_chunk(pos).is_none().then_some(pos));
            if missing.iter().any(Option::is_some) {
                return Some((column, missing));
            }
        }
        None
    }

    fn spawn_pending(&mut self, id: WorldId, world: &VoxelWorld) {
        profiling::scope!("spawn_column_tasks");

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
    profiling::scope!("generate_column");

    missing.map(|layer| layer.map(|pos| generator.generate(pos)))
}

fn unload_outside(
    world: &mut VoxelWorld,
    previous: ChunkLoadAnchor,
    target: ChunkLoadAnchor,
) -> Vec<ChunkPos> {
    profiling::scope!("unload_outside");

    let mut unloaded = Vec::new();
    // for_each обходит отрезки строки по очереди без выбора отрезка для каждой позиции.
    previous.positions_outside(target).for_each(|pos| {
        // Чанк мог остаться в очереди до смены якоря и так и не попасть в мир.
        if world.remove_chunk(pos).is_some() {
            unloaded.push(pos);
        }
    });
    unloaded
}

#[cfg(test)]
mod tests {
    use super::MAX_IN_FLIGHT;
    use crate::{ChunkLoadAnchor, ChunkLoadQueue};
    use bevy::{app::TaskPoolOptions, platform::collections::HashSet};
    use std::time::{Duration, Instant};
    use vs_world::{
        BlockPos, BlockRegistry, BlockType, Chunk, ChunkPos, VoxelWorld, VoxelWorlds, WorldId,
    };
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

    /// Эталон перебирает все колонны по одной, без масок и слияния строк.
    fn check_pending_order(
        queue: &mut ChunkLoadQueue,
        target: ChunkLoadAnchor,
        world: &VoxelWorld,
    ) {
        let mut expected: Vec<_> = target
            .columns()
            .filter(|column| !queue.in_flight.contains_key(&(target.world(), *column)))
            .filter(|column| column.iter().any(|&pos| world.get_chunk(pos).is_none()))
            .collect();
        expected.sort_unstable_by_key(|&[pos, _]| {
            (target.distance_squared(pos.x(), pos.z()), pos.z(), pos.x())
        });
        for column in expected {
            assert_eq!(queue.pending.pop(target, world), Some(column), "{target:?}");
        }
        assert!(queue.pending.is_empty(), "{target:?}");
    }

    #[test]
    fn row_merge_matches_sort_across_full_groups_and_world_edges() {
        let mut world = VoxelWorld::new();
        // Между двумя неполными колоннами лежат две целиком загруженные группы X.
        for x in -65..=64 {
            for y in [7, 8] {
                if (x, y) != (-65, 7) && (x, y) != (64, 8) {
                    let pos = ChunkPos::new(x, y, -1).unwrap();
                    assert!(world.try_insert_chunk(pos, Chunk::new()).is_ok());
                }
            }
        }
        let min = BlockPos::new(i32::MIN, 0, i32::MIN).split().0;
        let max = BlockPos::new(i32::MAX, 0, i32::MAX).split().0;
        let mut queue = ChunkLoadQueue::new(generator());
        for (center, radius) in [
            (ChunkPos::new(-65, 7, -1).unwrap(), 0),
            (ChunkPos::new(0, 7, -1).unwrap(), 0),
            (ChunkPos::new(-1, 7, -1).unwrap(), 65),
            (min, 2),
            (max, 2),
        ] {
            let target = ChunkLoadAnchor::around(WORLD, center, radius);
            queue.rebuild(target, &world);
            check_pending_order(&mut queue, target, &world);
        }
    }

    #[test]
    fn rebuilding_preserves_only_tasks_in_the_overlap_without_queuing_them_twice() {
        TaskPoolOptions::default().create_default_pools();
        let center = ChunkPos::new(0, 0, 0).unwrap();
        let start = ChunkLoadAnchor::around(WORLD, center, 2);
        let mut world = VoxelWorld::new();
        // В X = −1 нужен только верхний слой, в X = 2 оба слоя уже есть.
        for (x, y) in [(-1, 7), (2, 7), (2, 8)] {
            let pos = ChunkPos::new(x, y, 0).unwrap();
            assert!(world.try_insert_chunk(pos, Chunk::new()).is_ok());
        }
        let mut queue = ChunkLoadQueue::new(generator());
        queue.rebuild(start, &world);
        queue.spawn_pending(WORLD, &world);
        assert_eq!(queue.in_flight.len(), MAX_IN_FLIGHT);
        let mut retained: HashSet<_> = queue.in_flight.keys().copied().collect();

        // До опроса результатов отменяем задачи при Z < 0, затем возвращаем их
        // в очередь. В расширенной области сохранённые задачи встретятся только после
        // нескольких выдач из тех же строк. Те же номера битов есть и в других группах X.
        let shifted = start.with_center(ChunkPos::new(0, 0, 2).unwrap());
        let expanded = ChunkLoadAnchor::around(WORLD, ChunkPos::new(-8, 0, 0).unwrap(), 64);
        retained.retain(|(_, [lower, _])| lower.z() >= 0);
        for target in [shifted, expanded] {
            queue.rebuild(target, &world);
            assert_eq!(
                queue.in_flight.keys().copied().collect::<HashSet<_>>(),
                retained
            );

            check_pending_order(&mut queue, target, &world);
        }
        queue.rebuild(expanded, &world);
        queue.spawn_pending(WORLD, &world);
        assert_eq!(queue.in_flight.len(), MAX_IN_FLIGHT);

        let other = ChunkLoadAnchor::around(WorldId::new(2).unwrap(), center, 2);
        let other_world = VoxelWorld::new();
        queue.rebuild(other, &other_world);
        assert!(queue.in_flight.is_empty());
        check_pending_order(&mut queue, other, &other_world);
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
