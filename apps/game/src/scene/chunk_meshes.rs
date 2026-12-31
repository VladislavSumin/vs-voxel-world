use crate::meshing::{self, ChunkNeighbors, MeshData};
use bevy::{
    ecs::system::SystemParam,
    platform::collections::{HashMap, HashSet, hash_map::Entry},
    prelude::{
        Assets, Color, Commands, Deref, DerefMut, Entity, Handle, IVec3, Mesh, Mesh3d,
        MeshMaterial3d, PopulatedMessageReader, Query, Res, ResMut, Resource, StandardMaterial,
        Transform,
    },
};
use std::sync::Arc;
use vs_world::{CHUNK_EDGE, Chunk, ChunkPos, CubeFace, VoxelWorld, VoxelWorlds, WorldId};
use vs_world_streaming::{ChunkChanges, LoadedWorlds};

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

/// Ожидающие обновления мешей. Для каждого адреса храним один запрос без снимков чанков.
#[derive(Resource, Default)]
pub(super) struct ChunkMeshQueue {
    pending: HashSet<(WorldId, ChunkPos)>,
}

impl ChunkMeshQueue {
    /// Добавляем изменившиеся чанки и загруженных соседей по граням.
    /// Адреса выгруженных чанков нужны для удаления их мешей.
    fn enqueue_changes(&mut self, changes: &ChunkChanges, worlds: &VoxelWorlds) {
        let groups = [
            (changes.loaded_world, &changes.loaded),
            (changes.unloaded_world, &changes.unloaded),
        ];
        for (world_id, positions) in groups {
            let world = &worlds[world_id];
            for &pos in positions {
                self.pending.insert((world_id, pos));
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

    /// Извлекает адреса в произвольном порядке. При досрочном завершении
    /// обхода `extract_if` оставляет неизвлечённые адреса в очереди.
    fn take_pending(&mut self) -> impl Iterator<Item = (WorldId, ChunkPos)> {
        self.pending.extract_if(|_| true)
    }

    fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
}

pub(super) fn enqueue_chunk_meshes(
    mut changes: PopulatedMessageReader<ChunkChanges>,
    worlds: Res<LoadedWorlds>,
    mut queue: ResMut<ChunkMeshQueue>,
) {
    for change in changes.read() {
        queue.enqueue_changes(change, &worlds);
    }
}

pub(super) fn chunk_meshing_needed(queue: Res<ChunkMeshQueue>) -> bool {
    !queue.is_empty()
}

pub(super) fn process_chunk_meshes(
    mut queue: ResMut<ChunkMeshQueue>,
    worlds: Res<LoadedWorlds>,
    mut writer: ChunkMeshWriter,
) {
    for (world_id, pos) in queue.take_pending() {
        // Пока запрос ждал, чанк могли выгрузить и загрузить снова.
        let input = ChunkMeshInput::from_world(&worlds[world_id], pos);
        let data = input.and_then(ChunkMeshInput::build);
        writer.apply((world_id, pos), data);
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
    use super::{ChunkChanges, ChunkMeshInput, ChunkMeshQueue};
    use crate::scene::STONE;
    use bevy::platform::collections::HashSet;
    use bevy::prelude::Mesh;
    use vs_world::{
        BlockPos, BlockRegistry, BlockState, Chunk, ChunkPos, VoxelWorld, VoxelWorlds, WorldId,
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
        let expected = [
            (earth, left),
            (earth, center),
            (moon, center),
            (moon, right),
            (moon, above),
        ];
        let mut queue = ChunkMeshQueue::default();
        queue.enqueue_changes(&changes, &worlds);
        assert_eq!(
            queue.take_pending().collect::<HashSet<_>>(),
            expected.into_iter().collect()
        );
    }

    #[test]
    fn partial_processing_keeps_pending_requests_and_allows_requeueing() {
        let id = WorldId::new(1).unwrap();
        let mut worlds = VoxelWorlds::new();
        assert!(worlds.try_insert(id, VoxelWorld::new()).is_ok());
        let [a, b, c] = [0, 1, 2].map(|x| ChunkPos::new(x, 0, 0).unwrap());
        let unload = |unloaded| ChunkChanges {
            loaded_world: id,
            loaded: vec![],
            unloaded_world: id,
            unloaded,
        };

        let mut queue = ChunkMeshQueue::default();
        queue.enqueue_changes(&unload(vec![a, b]), &worlds);
        let (_, processed) = queue.take_pending().next().unwrap();

        // Повторяем только обработанный адрес. Второй должен сохраниться сам.
        queue.enqueue_changes(&unload(vec![processed, c]), &worlds);
        queue.enqueue_changes(&unload(vec![c]), &worlds);
        let pending: Vec<_> = queue.take_pending().collect();
        assert_eq!(pending.len(), 3);
        for pos in [a, b, c] {
            assert!(pending.contains(&(id, pos)));
        }
        assert!(queue.is_empty());
    }
}
