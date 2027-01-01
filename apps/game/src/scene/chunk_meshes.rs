mod pending_mesh_requests;

use crate::meshing::{self, ChunkNeighbors, MeshData};
use bevy::{
    ecs::system::SystemParam,
    platform::collections::{HashMap, HashSet, hash_map::Entry},
    prelude::{
        Assets, Color, Commands, Deref, DerefMut, Entity, Handle, IVec3, Mesh, Mesh3d,
        MeshMaterial3d, PopulatedMessageReader, Query, Res, ResMut, Resource, Single,
        StandardMaterial, Transform,
    },
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};
use pending_mesh_requests::PendingMeshRequests;
use std::sync::Arc;
use vs_world::{
    CHUNK_EDGE, Chunk, ChunkPos, ChunkRevision, CubeFace, VoxelWorld, VoxelWorlds, WorldId,
};
use vs_world_streaming::{ChunkChanges, ChunkLoadAnchor, LoadedWorlds};

// Одна полная порция загрузчика — девять колонн по два чанка.
const MAX_IN_FLIGHT: usize = 18;

#[derive(Resource, Deref)]
struct ChunkMaterials([Handle<StandardMaterial>; 2]);

/// Сущности отрисовки по полному адресу чанка. Чанки без видимых граней сюда не попадают.
#[derive(Resource, Default, Deref, DerefMut)]
pub(super) struct ChunkMeshEntities(HashMap<(WorldId, ChunkPos), Entity>);

pub(super) fn setup_chunk_materials(
    mut commands: Commands,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let green = Color::srgb_u8(0x34, 0xD3, 0x99);
    let amber = Color::srgb_u8(0xFB, 0xBF, 0x24);
    let chunk_materials = [green, amber].map(|base_color| {
        materials.add(StandardMaterial {
            base_color,
            perceptual_roughness: 0.8,
            ..Default::default()
        })
    });
    commands.insert_resource(ChunkMaterials(chunk_materials));
}

/// Для одного адреса допускаем одну запущенную задачу и один запрос на перестройку.
#[derive(Resource, Default)]
pub(super) struct ChunkMeshQueue {
    pending: PendingMeshRequests,
    in_flight: HashMap<(WorldId, ChunkPos), ChunkMeshTask>,
    removals: HashSet<(WorldId, ChunkPos)>,
    // Временный буфер для повторных запросов к ещё занятым адресам.
    deferred: Vec<(WorldId, ChunkPos)>,
}

impl ChunkMeshQueue {
    pub(super) fn is_empty(&self) -> bool {
        self.pending.is_empty() && self.in_flight.is_empty() && self.removals.is_empty()
    }

    /// Добавляем изменившиеся чанки и загруженных соседей по граням.
    fn enqueue_changes(&mut self, changes: &ChunkChanges, worlds: &VoxelWorlds) {
        let groups = [
            (changes.loaded_world, &changes.loaded),
            (changes.unloaded_world, &changes.unloaded),
        ];
        for (world_id, positions) in groups {
            let world = &worlds[world_id];
            for &pos in positions {
                // За один кадр чанк могли выгрузить и снова загрузить.
                let address = (world_id, pos);
                if world.get_chunk(pos).is_some() {
                    self.removals.remove(&address);
                    self.pending.insert(address);
                } else {
                    self.pending.remove(address);
                    self.removals.insert(address);
                }
                for face in CubeFace::ALL {
                    if let Some(neighbor) = pos.neighbor(face)
                        && world.get_chunk(neighbor).is_some()
                    {
                        self.pending.insert((world_id, neighbor));
                    }
                }
            }
        }
    }

    fn apply_ready(&mut self, worlds: &VoxelWorlds, writer: &mut ChunkMeshWriter) {
        profiling::scope!("apply_ready_meshes");

        self.in_flight.retain(|&address, mesh_task| {
            let Some(data) = check_ready(&mut mesh_task.task) else {
                return true;
            };
            if self.pending.contains(address) {
                return false;
            }

            let (world_id, pos) = address;
            let Some(current) = worlds
                .get(world_id)
                .and_then(|world| ChunkMeshRevisions::from_world(world, pos))
            else {
                return false;
            };
            // Проверяем даже пустой результат, иначе устаревшая задача удалит видимый меш.
            if current == mesh_task.revisions {
                profiling::scope!("apply_mesh");

                writer.apply(address, data);
            } else {
                self.pending.insert(address);
            }
            false
        });
    }

    fn spawn_pending(&mut self, worlds: &VoxelWorlds, anchor: Option<ChunkLoadAnchor>) {
        profiling::scope!("spawn_mesh_tasks");

        if self.in_flight.len() == MAX_IN_FLIGHT || self.pending.is_empty() {
            return;
        }
        let pool = AsyncComputeTaskPool::get();
        for address @ (world_id, pos) in self.pending.extract_nearest(anchor) {
            let Entry::Vacant(slot) = self.in_flight.entry(address) else {
                // Повторный запрос не должен мешать запуску следующих по приоритету.
                self.deferred.push(address);
                continue;
            };
            if let Some(world) = worlds.get(world_id)
                && let Some(task) = ChunkMeshTask::spawn(pool, world, pos)
            {
                slot.insert(task);
                if self.in_flight.len() == MAX_IN_FLIGHT {
                    break;
                }
            }
        }
        for address in self.deferred.drain(..) {
            self.pending.insert(address);
        }
    }
}

pub(super) fn enqueue_chunk_meshes(
    mut changes: PopulatedMessageReader<ChunkChanges>,
    worlds: Res<LoadedWorlds>,
    mut queue: ResMut<ChunkMeshQueue>,
) {
    profiling::scope!("enqueue_mesh_requests");

    for change in changes.read() {
        queue.enqueue_changes(change, &worlds);
    }
}

pub(super) fn chunk_meshing_needed(queue: Res<ChunkMeshQueue>) -> bool {
    !queue.is_empty()
}

pub(super) fn process_chunk_meshes(
    anchor: Option<Single<&ChunkLoadAnchor>>,
    mut queue: ResMut<ChunkMeshQueue>,
    worlds: Res<LoadedWorlds>,
    mut writer: ChunkMeshWriter,
) {
    {
        profiling::scope!("remove_unloaded_meshes");

        // Выгрузка не ждёт свободного места в пуле.
        for address in queue.removals.drain() {
            writer.apply(address, None);
        }
    }
    // До получения результата даже завершённая задача занимает место в лимите.
    queue.apply_ready(&worlds, &mut writer);
    queue.spawn_pending(&worlds, anchor.map(Single::into_inner).copied());
}

struct ChunkMeshTask {
    revisions: ChunkMeshRevisions,
    task: Task<Option<MeshData>>,
}

impl ChunkMeshTask {
    fn spawn(pool: &AsyncComputeTaskPool, world: &VoxelWorld, pos: ChunkPos) -> Option<Self> {
        // За одно неизменяемое заимствование мира получаем снимки и их версии.
        let input = ChunkMeshInput::from_world(world, pos)?;
        let revisions = ChunkMeshRevisions::from_world(world, pos)?;
        let task = pool.spawn(async move { input.build() });
        Some(Self { revisions, task })
    }
}

/// Версии всех чанков, от которых зависит геометрия. Отсутствие соседа тоже важно.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ChunkMeshRevisions {
    center: ChunkRevision,
    neighbors: [Option<ChunkRevision>; 6],
}

impl ChunkMeshRevisions {
    fn from_world(world: &VoxelWorld, pos: ChunkPos) -> Option<Self> {
        Some(Self {
            center: world.chunk_revision(pos)?,
            neighbors: CubeFace::ALL.map(|face| world.chunk_revision(pos.neighbor(face)?)),
        })
    }
}

/// Снимки чанка и его соседей сохраняют состояние на момент подготовки меша.
struct ChunkMeshInput {
    chunk: Arc<Chunk>,
    neighbors: ChunkNeighbors,
}

impl ChunkMeshInput {
    fn from_world(world: &VoxelWorld, pos: ChunkPos) -> Option<Self> {
        Some(Self {
            chunk: world.snapshot_chunk(pos)?,
            neighbors: ChunkNeighbors::from_world(world, pos),
        })
    }

    fn build(self) -> Option<MeshData> {
        profiling::scope!("build_chunk_mesh");

        meshing::opaque_chunk(&self.chunk, &self.neighbors)
    }
}

/// Параметры системы для применения готовой геометрии к ассетам и сущностям Bevy.
#[derive(SystemParam)]
pub(super) struct ChunkMeshWriter<'w, 's> {
    commands: Commands<'w, 's>,
    entities: ResMut<'w, ChunkMeshEntities>,
    // `'static` задаём в типе запроса. Ссылка из get() живёт в пределах заимствования Query.
    mesh_handles: Query<'w, 's, &'static Mesh3d>,
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: Res<'w, ChunkMaterials>,
}

impl ChunkMeshWriter<'_, '_> {
    /// При выгрузке чанка и при исчезновении последней видимой грани удаляем его меш.
    fn apply(&mut self, address: (WorldId, ChunkPos), data: Option<MeshData>) {
        let Some(data) = data else {
            if let Some(entity) = self.entities.remove(&address) {
                self.commands.entity(entity).despawn();
            }
            return;
        };
        match self.entities.entry(address) {
            Entry::Vacant(entry) => {
                // Оба чанка одной колонны получают один цвет.
                let (_, pos) = address;
                let color_index = (pos.x() + pos.z()).rem_euclid(2) as usize;
                let entity = self
                    .commands
                    .spawn((
                        Mesh3d(self.meshes.add(data)),
                        MeshMaterial3d(self.materials[color_index].clone()),
                        chunk_transform(pos),
                    ))
                    .id();
                entry.insert(entity);
            }
            Entry::Occupied(entry) => {
                // У каждого чанка свой меш. Bevy заметит замену геометрии и обновит Aabb.
                let handle = self
                    .mesh_handles
                    .get(*entry.get())
                    .unwrap_or_else(|_| panic!("Missing Mesh3d at {address:?}"));
                let mut mesh = self
                    .meshes
                    .get_mut(&handle.0)
                    .unwrap_or_else(|| panic!("Missing mesh asset at {address:?}"));
                *mesh = data.into();
            }
        }
    }
}

fn chunk_transform(pos: ChunkPos) -> Transform {
    let position = IVec3::new(pos.x(), pos.y(), pos.z());
    Transform::from_translation(position.as_vec3() * f32::from(CHUNK_EDGE))
}

#[cfg(test)]
mod tests {
    use super::{
        ChunkChanges, ChunkLoadAnchor, ChunkMeshEntities, ChunkMeshInput, ChunkMeshQueue,
        ChunkMeshRevisions, MAX_IN_FLIGHT, enqueue_chunk_meshes, process_chunk_meshes,
    };
    use crate::scene::{
        DEMO_WORLD_ID, STONE,
        tests::{change_demo_chunks, scene_app},
    };
    use bevy::{
        app::TaskPoolOptions, ecs::system::RunSystemOnce, platform::collections::HashSet,
        prelude::Mesh, tasks::AsyncComputeTaskPool,
    };
    use vs_world::{
        BlockPos, BlockRegistry, BlockState, Chunk, ChunkPos, CubeFace, VoxelWorld, VoxelWorlds,
        WorldId,
    };

    #[test]
    fn mesh_input_preserves_the_chunk_and_its_neighbor_across_edits_and_reloads() {
        let registry = BlockRegistry::new(vec![STONE]).unwrap();
        let stone = BlockState::full(registry.id(STONE.key).unwrap());
        let block = BlockPos::new(0, 1, 1);
        let adjacent = BlockPos::new(-1, 1, 1);
        let center = block.split().0;
        let neighbor = adjacent.split().0;
        let mut world = VoxelWorld::new();
        for pos in [center, neighbor] {
            assert!(world.try_insert_chunk(pos, Chunk::new()).is_ok());
        }

        // В первом снимке грань на X = 0 открыта, во втором её закрывает сосед.
        world.set_block(block, Some(stone)).unwrap();
        let exposed = ChunkMeshInput::from_world(&world, center).unwrap();
        world.set_block(adjacent, Some(stone)).unwrap();
        let covered = ChunkMeshInput::from_world(&world, center).unwrap();

        world.set_block(block, None).unwrap();
        for pos in [center, neighbor] {
            world.remove_chunk(pos).unwrap();
            assert!(world.try_insert_chunk(pos, Chunk::new()).is_ok());
        }

        let has_boundary_face = |input: ChunkMeshInput| {
            let mesh = Mesh::from(input.build().unwrap());
            mesh.triangles()
                .unwrap()
                .any(|triangle| triangle.vertices.iter().all(|p| p.x == 0.0))
        };
        assert!(has_boundary_face(exposed));
        assert!(!has_boundary_face(covered));
        let current = ChunkMeshInput::from_world(&world, center).unwrap();
        assert!(current.build().is_none());
    }

    #[test]
    fn mesh_revisions_distinguish_an_absent_neighbor_from_an_empty_one_on_each_face() {
        let center = ChunkPos::new(0, 0, 0).unwrap();
        let mut world = VoxelWorld::new();
        assert!(world.try_insert_chunk(center, Chunk::new()).is_ok());
        let revisions = |world: &VoxelWorld| ChunkMeshRevisions::from_world(world, center).unwrap();
        let isolated = revisions(&world);

        for face in CubeFace::ALL {
            let neighbor = center.neighbor(face).unwrap();
            assert!(world.try_insert_chunk(neighbor, Chunk::new()).is_ok());
            assert_ne!(revisions(&world), isolated, "{face:?}");
            world.remove_chunk(neighbor).unwrap();
            assert_eq!(revisions(&world), isolated, "{face:?}");
        }
    }

    #[test]
    fn changes_affect_only_their_own_addresses_and_loaded_face_neighbors_in_each_world() {
        let earth = WorldId::new(1).unwrap();
        let moon = WorldId::new(2).unwrap();
        let center = ChunkPos::new(0, 0, 0).unwrap();
        let left = ChunkPos::new(-1, 0, 0).unwrap();
        let right = ChunkPos::new(1, 0, 0).unwrap();
        let above = ChunkPos::new(0, 1, 0).unwrap();

        // После изменений загружены одинаковые позиции. На Земле центр потерял
        // одного соседа, на Луне получил сразу двух. Другие чанки Земли не затронуты.
        let mut worlds = VoxelWorlds::new();
        for id in [earth, moon] {
            let mut world = VoxelWorld::new();
            for pos in [center, right, above] {
                assert!(world.try_insert_chunk(pos, Chunk::new()).is_ok());
            }
            assert!(worlds.try_insert(id, world).is_ok());
        }
        let changes = ChunkChanges {
            unloaded_world: earth,
            unloaded: vec![left],
            loaded_world: moon,
            loaded: vec![right, above],
        };
        let mut queue = ChunkMeshQueue::default();
        queue.pending.insert((earth, left));
        queue.enqueue_changes(&changes, &worlds);
        assert_eq!(
            queue.pending.extract_nearest(None).collect::<HashSet<_>>(),
            HashSet::from([
                (earth, center),
                (moon, center),
                (moon, right),
                (moon, above)
            ])
        );
        assert_eq!(queue.removals, HashSet::from([(earth, left)]));
    }

    #[test]
    fn moving_anchor_reorders_meshes_without_new_chunk_changes() {
        let mut app = scene_app();
        app.update();
        let id = DEMO_WORLD_ID;
        let pos = |x: usize| ChunkPos::new(x as i32, 7, 0).unwrap();
        let last = 2 * MAX_IN_FLIGHT;
        let loaded = (0..=last).map(|x| (pos(x), Chunk::new())).collect();
        change_demo_chunks(&mut app, loaded, vec![]);

        let world = app.world_mut();
        let anchor = ChunkLoadAnchor::around(id, pos(0), last as u16);
        let entity = world.spawn(anchor).id();
        world.run_system_once(enqueue_chunk_meshes).unwrap();
        world.run_system_once(process_chunk_meshes).unwrap();

        // Гарантируем хотя бы одно свободное место, независимо от скорости пула.
        let mut queue = world.resource_mut::<ChunkMeshQueue>();
        queue.in_flight.remove(&(id, pos(0))).unwrap();
        world
            .entity_mut(entity)
            .insert(anchor.with_center(pos(last)));
        world.run_system_once(process_chunk_meshes).unwrap();

        // После разворота даже при полной выдаче средний чанк останется последним.
        let queue = world.resource::<ChunkMeshQueue>();
        assert!(queue.in_flight.contains_key(&(id, pos(last))));
        assert!(queue.pending.contains((id, pos(MAX_IN_FLIGHT))));
    }

    #[test]
    fn uncollected_tasks_reserve_slots_and_defer_repeated_requests() {
        TaskPoolOptions::default().create_default_pools();
        let id = WorldId::new(1).unwrap();
        let mut worlds = VoxelWorlds::new();
        let mut world = VoxelWorld::new();
        let mut changes = ChunkChanges {
            loaded_world: id,
            loaded: vec![],
            unloaded_world: id,
            unloaded: vec![],
        };
        for x in 0..=MAX_IN_FLIGHT {
            let pos = ChunkPos::new(x as i32, 0, 0).unwrap();
            assert!(world.try_insert_chunk(pos, Chunk::new()).is_ok());
            changes.loaded.push(pos);
        }
        assert!(worlds.try_insert(id, world).is_ok());

        let mut queue = ChunkMeshQueue::default();
        let center = changes.loaded[MAX_IN_FLIGHT];
        let anchor = Some(ChunkLoadAnchor::around(id, center, MAX_IN_FLIGHT as u16));
        let waiting = (id, changes.loaded[0]);
        queue.enqueue_changes(&changes, &worlds);
        queue.spawn_pending(&worlds, anchor);
        assert_eq!(queue.in_flight.len(), MAX_IN_FLIGHT);
        assert!(!queue.in_flight.contains_key(&waiting));
        assert!(queue.pending.contains(waiting));

        // Все места ещё заняты, в том числе у уже завершившихся задач.
        queue.pending.insert((id, center));
        queue.spawn_pending(&worlds, anchor);
        assert_eq!(queue.in_flight.len(), MAX_IN_FLIGHT);
        assert!(queue.pending.contains(waiting));

        // Освобождаем одно место. Ближайший адрес занят, следующий уже отсутствует
        // в мире. Задача для дальнего чанка должна стартовать в этой же порции.
        queue.in_flight.remove(&(id, changes.loaded[1])).unwrap();
        queue
            .pending
            .insert((id, center.neighbor(CubeFace::PosX).unwrap()));
        queue.spawn_pending(&worlds, anchor);
        assert_eq!(queue.in_flight.len(), MAX_IN_FLIGHT);
        assert!(queue.in_flight.contains_key(&waiting));
        assert!(queue.pending.extract_nearest(anchor).eq([(id, center)]));
    }

    #[test]
    fn unloading_despawns_the_mesh_even_when_all_slots_are_busy() {
        let mut app = scene_app();
        app.update();
        let loaded = (0..MAX_IN_FLIGHT)
            .map(|x| (ChunkPos::new(x as i32, 0, 0).unwrap(), Chunk::new()))
            .collect();
        change_demo_chunks(&mut app, loaded, vec![]);
        app.update();

        let world = app.world_mut();
        let pos = ChunkPos::new(0, 0, 0).unwrap();
        let address = (DEMO_WORLD_ID, pos);
        let entity = world.spawn_empty().id();
        world
            .resource_mut::<ChunkMeshEntities>()
            .insert(address, entity);

        // Занимаем все места, включая задачу выгружаемого чанка, без блокировки потоков.
        let pool = AsyncComputeTaskPool::get();
        let mut queue = world.resource_mut::<ChunkMeshQueue>();
        for mesh_task in queue.in_flight.values_mut() {
            mesh_task.task = pool.spawn(std::future::pending());
        }
        change_demo_chunks(&mut app, vec![], vec![pos]);
        app.update();

        let world = app.world();
        assert!(world.get_entity(entity).is_err());
        assert!(!world.resource::<ChunkMeshEntities>().contains_key(&address));
        assert_eq!(
            world.resource::<ChunkMeshQueue>().in_flight.len(),
            MAX_IN_FLIGHT
        );
    }
}
