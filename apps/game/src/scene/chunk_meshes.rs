use super::LoadedWorlds;
use crate::meshing;
use bevy::{
    platform::collections::{HashMap, HashSet, hash_map::Entry},
    prelude::{
        Assets, Color, Commands, Deref, DerefMut, Entity, Handle, IVec3, In, Mesh, Mesh3d,
        MeshMaterial3d, Query, Res, ResMut, Resource, StandardMaterial, Transform,
    },
};
use vs_world::{CHUNK_EDGE, ChunkPos, CubeFace, VoxelWorlds, WorldId};
use vs_world_streaming::ChunkChanges;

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
    In(changes): In<Option<ChunkChanges>>,
    worlds: Res<LoadedWorlds>,
    mut commands: Commands,
    mut entities: ResMut<ChunkMeshEntities>,
    mesh_handles: Query<&Mesh3d>,
    mut meshes: ResMut<Assets<Mesh>>,
    materials: Res<ChunkMaterials>,
) {
    let Some(changes) = changes else {
        return;
    };
    for &pos in &changes.unloaded {
        entities.despawn((changes.unloaded_world, pos), &mut commands);
    }

    for (world_id, pos) in chunks_to_mesh(&changes, &worlds) {
        let address = (world_id, pos);
        let world = worlds
            .get(world_id)
            .unwrap_or_else(|| panic!("Missing world {world_id:?}"));
        let chunk = world
            .get_chunk(pos)
            .unwrap_or_else(|| panic!("Missing chunk at {pos:?} in {world_id:?}"));
        let neighbors = meshing::ChunkNeighbors::from_world(world, pos);
        let Some(data) = meshing::opaque_chunk(chunk, &neighbors) else {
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

/// Новые чанки и их соседи, а также соседи выгруженных чанков.
/// Мир уже содержит все изменения. Каждый адрес обрабатываем один раз,
/// даже если у чанка одновременно изменились несколько соседей.
fn chunks_to_mesh(changes: &ChunkChanges, worlds: &VoxelWorlds) -> HashSet<(WorldId, ChunkPos)> {
    let mut affected: HashSet<_> = changes
        .loaded
        .iter()
        .map(|&pos| (changes.loaded_world, pos))
        .collect();

    for (world_id, positions) in [
        (changes.loaded_world, &changes.loaded),
        (changes.unloaded_world, &changes.unloaded),
    ] {
        let world = worlds
            .get(world_id)
            .unwrap_or_else(|| panic!("Missing world {world_id:?}"));
        for pos in positions {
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
    use super::{ChunkChanges, chunks_to_mesh};
    use vs_world::{Chunk, ChunkPos, VoxelWorld, VoxelWorlds, WorldId};

    #[test]
    fn only_face_neighbors_in_the_affected_world_are_rebuilt() {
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
            (earth, center),
            (moon, center),
            (moon, right),
            (moon, above),
        ];
        assert_eq!(
            chunks_to_mesh(&changes, &worlds),
            expected.into_iter().collect()
        );
    }
}
