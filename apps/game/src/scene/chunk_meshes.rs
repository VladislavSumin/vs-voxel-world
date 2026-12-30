use super::{LoadedWorlds, load_anchor::ChunkChanges};
use crate::meshing;
use bevy::{
    platform::collections::{HashMap, hash_map::Entry},
    prelude::{
        Assets, Color, Commands, Deref, DerefMut, Entity, Handle, IVec3, In, Mesh, Mesh3d,
        MeshMaterial3d, Res, ResMut, Resource, StandardMaterial, Transform,
    },
};
use vs_world::{CHUNK_EDGE, ChunkPos, WorldId};

#[derive(Resource, Deref)]
pub(super) struct ChunkMaterials([Handle<StandardMaterial>; 2]);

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

pub(super) fn sync_chunk_meshes(
    In(changes): In<Option<ChunkChanges>>,
    worlds: Res<LoadedWorlds>,
    mut commands: Commands,
    mut entities: ResMut<ChunkMeshEntities>,
    mut meshes: ResMut<Assets<Mesh>>,
    materials: Res<ChunkMaterials>,
) {
    let Some(changes) = changes else {
        return;
    };
    for pos in changes.unloaded {
        if let Some(entity) = entities.remove(&(changes.unloaded_world, pos)) {
            commands.entity(entity).despawn();
        }
    }

    let world_id = changes.loaded_world;
    let world = worlds
        .get(world_id)
        .unwrap_or_else(|| panic!("Missing world {world_id:?}"));
    for pos in changes.loaded {
        let chunk = world
            .get_chunk(pos)
            .unwrap_or_else(|| panic!("Missing chunk at {pos:?} in {world_id:?}"));
        let neighbors = meshing::ChunkNeighbors::from_world(world, pos);
        let Some(data) = meshing::opaque_chunk(chunk, &neighbors) else {
            continue;
        };
        let address = (world_id, pos);
        let Entry::Vacant(entry) = entities.entry(address) else {
            panic!("Duplicate chunk mesh at {address:?}");
        };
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
}

fn chunk_transform(pos: ChunkPos) -> Transform {
    let position = IVec3::new(pos.x(), pos.y(), pos.z());
    Transform::from_translation(position.as_vec3() * f32::from(CHUNK_EDGE))
}
