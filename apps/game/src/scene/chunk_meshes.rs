use crate::meshing;
use bevy::{
    platform::collections::{HashMap, HashSet, hash_map::Entry},
    prelude::{
        Assets, Color, Commands, Deref, DerefMut, Entity, Handle, IVec3, Mesh, Mesh3d,
        MeshMaterial3d, PopulatedMessageReader, Query, Res, ResMut, Resource, StandardMaterial,
        Transform,
    },
};
use vs_world::{CHUNK_EDGE, ChunkPos, CubeFace, VoxelWorlds, WorldId};
use vs_world_streaming::{ChunkChanges, LoadedWorlds};

#[derive(Resource, Deref)]
pub(super) struct ChunkMaterials([Handle<StandardMaterial>; 2]);

/// Сущности отрисовки по полному адресу чанка. Чанки без видимых граней сюда не попадают.
#[derive(Resource, Default, Deref, DerefMut)]
pub(super) struct ChunkMeshEntities(HashMap<(WorldId, ChunkPos), Entity>);

impl ChunkMeshEntities {
    fn despawn(&mut self, address: (WorldId, ChunkPos), commands: &mut Commands) {
        if let Some(entity) = self.remove(&address) {
            commands.entity(entity).despawn();
        }
    }
}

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

pub(super) fn sync_chunk_meshes(
    mut changes: PopulatedMessageReader<ChunkChanges>,
    worlds: Res<LoadedWorlds>,
    mut commands: Commands,
    mut entities: ResMut<ChunkMeshEntities>,
    mesh_handles: Query<&Mesh3d>,
    mut meshes: ResMut<Assets<Mesh>>,
    materials: Res<ChunkMaterials>,
) {
    for (world_id, pos) in affected_chunks(changes.read(), &worlds) {
        let address = (world_id, pos);
        let world = &worlds[world_id];
        // За кадр чанк могли выгрузить и загрузить снова. Решение принимаем по состоянию мира.
        let data = world.get_chunk(pos).and_then(|chunk| {
            let neighbors = meshing::ChunkNeighbors::from_world(world, pos);
            meshing::opaque_chunk(chunk, &neighbors)
        });
        let Some(data) = data else {
            entities.despawn(address, &mut commands);
            continue;
        };
        match entities.entry(address) {
            Entry::Vacant(entry) => {
                // Оба чанка одной колонны получают один цвет.
                let color_index = (pos.x() + pos.z()).rem_euclid(2) as usize;
                let entity = commands
                    .spawn((
                        Mesh3d(meshes.add(data)),
                        MeshMaterial3d(materials[color_index].clone()),
                        chunk_transform(pos),
                    ))
                    .id();
                entry.insert(entity);
            }
            Entry::Occupied(entry) => {
                // У каждого чанка свой меш. Bevy заметит замену геометрии и обновит Aabb.
                let handle = mesh_handles
                    .get(*entry.get())
                    .unwrap_or_else(|_| panic!("Missing Mesh3d at {address:?}"));
                let mut mesh = meshes
                    .get_mut(&handle.0)
                    .unwrap_or_else(|| panic!("Missing mesh asset at {address:?}"));
                *mesh = data.into();
            }
        }
    }
}

/// Объединяем адреса из всех сообщений и добавляем загруженных соседей по граням.
/// Адреса выгруженных чанков тоже нужны для удаления их мешей.
fn affected_chunks<'a>(
    changes: impl IntoIterator<Item = &'a ChunkChanges>,
    worlds: &VoxelWorlds,
) -> HashSet<(WorldId, ChunkPos)> {
    let mut affected = HashSet::default();
    let groups = changes.into_iter().flat_map(|change| {
        [
            (change.loaded_world, &change.loaded),
            (change.unloaded_world, &change.unloaded),
        ]
    });
    for (world_id, positions) in groups {
        let world = &worlds[world_id];
        for &pos in positions {
            affected.insert((world_id, pos));
            for face in CubeFace::ALL {
                if let Some(neighbor) = pos.neighbor(face)
                    && world.get_chunk(neighbor).is_some()
                {
                    affected.insert((world_id, neighbor));
                }
            }
        }
    }
    affected
}

fn chunk_transform(pos: ChunkPos) -> Transform {
    let position = IVec3::new(pos.x(), pos.y(), pos.z());
    Transform::from_translation(position.as_vec3() * f32::from(CHUNK_EDGE))
}

#[cfg(test)]
mod tests {
    use super::{ChunkChanges, affected_chunks};
    use vs_world::{Chunk, ChunkPos, VoxelWorld, VoxelWorlds, WorldId};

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
        assert_eq!(
            affected_chunks([&changes], &worlds),
            expected.into_iter().collect()
        );
    }
}
