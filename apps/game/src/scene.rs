mod chunk_meshes;
#[cfg(test)]
mod tests;

use crate::camera::{CameraControlSystems, ControlledCamera};
use bevy::prelude::{
    App, Changed, Commands, Deref, DetectChangesMut, DirectionalLight, Entity, GlobalAmbientLight,
    IntoScheduleConfigs, Plugin, ResMut, Resource, Single, Startup, Transform, Update, Vec3, With,
};
use chunk_meshes::{
    ChunkMeshEntities, ChunkMeshQueue, chunk_meshing_needed, enqueue_chunk_meshes,
    process_chunk_meshes, setup_chunk_materials,
};
use vs_world::{BlockPos, BlockRegistry, BlockType, CHUNK_EDGE, ChunkPos, VoxelWorld, WorldId};
use vs_world_streaming::{
    ChunkLoadAnchor, ChunkStreamingPlugin, ChunkStreamingSystems, LoadedWorlds,
};
use vs_worldgen::{HeightField, TerrainGenerator};

const STONE: BlockType = BlockType { key: "vs:stone" };
const DEMO_WORLD_ID: WorldId = WorldId::new(1).expect("Invalid demo world ID");
const DEMO_HEIGHT_FIELD: HeightField = HeightField { seed: 42 };
const LOAD_RADIUS: u16 = 256;

pub(super) struct VoxelScenePlugin;

#[derive(Resource, Deref)]
struct BlockTypes(BlockRegistry);

impl Plugin for VoxelScenePlugin {
    fn build(&self, app: &mut App) {
        let registry = BlockRegistry::new(vec![STONE]).expect("Invalid demo block registry");
        let generator = TerrainGenerator {
            ground: registry.id(STONE.key).expect("Missing demo stone block"),
            height_field: DEMO_HEIGHT_FIELD,
        };
        app.add_plugins(ChunkStreamingPlugin { generator })
            .init_resource::<ChunkMeshEntities>()
            .init_resource::<ChunkMeshQueue>()
            .insert_resource(BlockTypes(registry))
            .add_systems(
                Startup,
                (setup_demo_world, setup_chunk_materials, setup_lighting),
            )
            .add_systems(
                Update,
                update_camera_load_anchor
                    .after(CameraControlSystems)
                    .before(ChunkStreamingSystems),
            )
            .add_systems(
                Update,
                (
                    enqueue_chunk_meshes,
                    process_chunk_meshes.run_if(chunk_meshing_needed),
                )
                    .chain()
                    .after(ChunkStreamingSystems),
            );
    }
}

fn setup_demo_world(mut worlds: ResMut<LoadedWorlds>) {
    assert!(
        worlds.try_insert(DEMO_WORLD_ID, VoxelWorld::new()).is_ok(),
        "Duplicate demo world ID {DEMO_WORLD_ID:?}"
    );
}

pub(super) fn initial_camera_transform() -> Transform {
    let half_edge = f32::from(CHUNK_EDGE) * 0.5;
    let center = Vec3::new(half_edge, 128.0, half_edge);
    Transform::from_translation(center + Vec3::new(64.0, 72.0, 64.0)).looking_at(center, Vec3::Y)
}

/// Чанк, в который попадает точка, независимо от загрузки его данных.
/// Для нечисловых, бесконечных и выходящих за сетку координат возвращает `None`.
pub(super) fn chunk_at(position: Vec3) -> Option<ChunkPos> {
    // В f32 значение i32::MAX округляется до 2³¹. Эту границу нужно исключить
    // до преобразования в i32, иначе точка попадёт в крайний блок мира.
    const LIMIT: f32 = -(i32::MIN as f32);
    let bounds = -LIMIT..LIMIT;
    if !position.to_array().iter().all(|v| bounds.contains(v)) {
        return None;
    }

    let cell = position.floor().as_ivec3();
    let (chunk, _) = BlockPos::new(cell.x, cell.y, cell.z).split();
    Some(chunk)
}

type CameraTransformChanged = (With<ControlledCamera>, Changed<Transform>);

fn update_camera_load_anchor(
    mut commands: Commands,
    camera: Single<(Entity, &Transform, Option<&mut ChunkLoadAnchor>), CameraTransformChanged>,
) {
    let (entity, transform, anchor) = camera.into_inner();
    let Some(center) = chunk_at(transform.translation) else {
        // В полёте сохраняем последний корректный якорь до возвращения камеры.
        assert!(
            anchor.is_some(),
            "Initial camera position outside the world grid"
        );
        return;
    };

    if let Some(mut anchor) = anchor {
        // Поворот и перемещение внутри колонны тоже меняют Transform.
        anchor.set_if_neq(anchor.with_center(center));
    } else {
        commands
            .entity(entity)
            .insert(ChunkLoadAnchor::around(DEMO_WORLD_ID, center, LOAD_RADIUS));
    }
}

fn setup_lighting(mut commands: Commands) {
    commands.spawn((
        DirectionalLight {
            illuminance: 3_500.0,
            ..Default::default()
        },
        // Свет падает под разными углами на верхние и боковые грани блоков.
        Transform::IDENTITY.looking_to(Vec3::new(-1.0, -3.0, -2.0), Vec3::Y),
    ));
    commands.insert_resource(GlobalAmbientLight {
        brightness: 400.0,
        ..Default::default()
    });
}
