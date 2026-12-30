mod chunk_meshes;
mod load_area;
mod loading;
#[cfg(test)]
mod tests;

use crate::camera::CameraControlSystems;
use bevy::prelude::{
    App, Commands, Deref, DerefMut, DirectionalLight, GlobalAmbientLight, IntoScheduleConfigs,
    IntoSystem, Plugin, Resource, Startup, Transform, Update, Vec3,
};
use chunk_meshes::{ChunkMeshEntities, setup_chunk_materials, sync_chunk_meshes};
pub(super) use load_area::chunk_at;
use loading::{setup_demo_world, sync_world_chunks};
use vs_world::{BlockRegistry, BlockType, CHUNK_EDGE, VoxelWorlds, WorldId};
use vs_worldgen::HeightField;

const STONE: BlockType = BlockType { key: "vs:stone" };
const DEMO_WORLD_ID: WorldId = WorldId::new(1).expect("Invalid demo world ID");
const DEMO_HEIGHT_FIELD: HeightField = HeightField { seed: 42 };
const LOAD_RADIUS: u16 = 6;

pub(super) struct VoxelScenePlugin;

#[derive(Resource, Default, Deref, DerefMut)]
struct LoadedWorlds(VoxelWorlds);

#[derive(Resource, Deref)]
struct BlockTypes(BlockRegistry);

impl Plugin for VoxelScenePlugin {
    fn build(&self, app: &mut App) {
        let registry = BlockRegistry::new(vec![STONE]).expect("Invalid demo block registry");
        app.init_resource::<LoadedWorlds>()
            .init_resource::<ChunkMeshEntities>()
            .insert_resource(BlockTypes(registry))
            .add_systems(
                Startup,
                (setup_demo_world, setup_chunk_materials, setup_lighting),
            )
            .add_systems(
                Update,
                sync_world_chunks
                    .pipe(sync_chunk_meshes)
                    .after(CameraControlSystems),
            );
    }
}

pub(super) fn initial_camera_transform() -> Transform {
    let half_edge = f32::from(CHUNK_EDGE) * 0.5;
    let center = Vec3::new(half_edge, 128.0, half_edge);
    Transform::from_translation(center + Vec3::new(64.0, 72.0, 64.0)).looking_at(center, Vec3::Y)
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
