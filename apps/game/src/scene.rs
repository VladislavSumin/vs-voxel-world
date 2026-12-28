use crate::meshing;
use bevy::prelude::{
    Assets, Color, Commands, DirectionalLight, GlobalAmbientLight, Mesh, Mesh3d, MeshMaterial3d,
    ResMut, StandardMaterial, Transform, Vec3,
};
use vs_world::{
    BlockRegistry, BlockState, BlockType, Chunk, LocalBlockPos, VOXELS_PER_AXIS, VoxelMask,
};

fn demo_chunk() -> Chunk {
    const STONE: BlockType = BlockType { key: "vs:stone" };
    let registry = BlockRegistry::new(vec![STONE]).expect("Invalid demo block registry");
    let stone = registry.id(STONE.key).expect("Missing demo stone block");
    let pos = |x, y, z| LocalBlockPos::new(x, y, z).expect("Demo block outside the chunk");
    let mut chunk = Chunk::new();
    for (x, y, z) in [(0, 0, 0), (1, 0, 0), (0, 0, 1), (1, 1, 0)] {
        chunk.set(pos(x, y, z), Some(BlockState::full(stone)));
    }

    let mut slab = VoxelMask::EMPTY;
    let mut stairs = VoxelMask::EMPTY;
    for voxel in VoxelMask::FULL.iter_filled() {
        slab.set_filled(voxel, voxel.y() < VOXELS_PER_AXIS / 2);
        stairs.set_filled(voxel, voxel.x() + voxel.y() < VOXELS_PER_AXIS);
    }
    chunk.set(pos(1, 0, 1), BlockState::new(stone, slab));
    chunk.set(pos(0, 1, 1), BlockState::new(stone, stairs));
    chunk
}

pub(super) fn spawn_demo_chunk(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // Конструкция касается только трёх граней чанка у начала координат.
    let air = Chunk::new();
    let neighbors = meshing::ChunkNeighbors {
        neg_x: Some(&air),
        neg_y: Some(&air),
        neg_z: Some(&air),
        ..Default::default()
    };
    let Some(data) = meshing::opaque_chunk(&demo_chunk(), &neighbors) else {
        return;
    };
    commands.spawn((
        Mesh3d(meshes.add(data)),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb_u8(0x34, 0xD3, 0x99),
            perceptual_roughness: 0.8,
            ..Default::default()
        })),
    ));
}

pub(super) fn setup_lighting(mut commands: Commands) {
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

#[cfg(test)]
mod tests {
    use super::{Assets, Mesh, Mesh3d, StandardMaterial, Vec3, spawn_demo_chunk};
    use bevy::{
        camera::primitives::MeshAabb,
        prelude::{App, GlobalTransform, Startup, TransformPlugin},
    };

    #[test]
    fn demo_chunk_uses_one_mesh_at_the_world_origin() {
        let mut app = App::new();
        app.add_plugins(TransformPlugin)
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_systems(Startup, spawn_demo_chunk);
        app.update();

        let (mesh, transform) = app
            .world_mut()
            .query::<(&Mesh3d, &GlobalTransform)>()
            .single(app.world())
            .expect("Expected exactly one chunk mesh");
        let mesh = app
            .world()
            .resource::<Assets<Mesh>>()
            .get(mesh)
            .expect("Missing chunk mesh");
        let bounds = mesh
            .clone()
            .transformed_by(transform.compute_transform())
            .get_aabb()
            .expect("Missing chunk bounds");
        assert_eq!(Vec3::from(bounds.min()), Vec3::ZERO);
        assert_eq!(Vec3::from(bounds.max()), Vec3::splat(2.0));
    }
}
