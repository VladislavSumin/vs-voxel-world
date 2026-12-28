use crate::meshing;
use bevy::prelude::{
    Assets, Color, Commands, DirectionalLight, GlobalAmbientLight, IVec3, Mesh, Mesh3d,
    MeshMaterial3d, ResMut, StandardMaterial, Transform, Vec3,
};
use vs_world::{
    BlockRegistry, BlockState, BlockType, CHUNK_EDGE, Chunk, ChunkPos, LocalBlockPos,
    VOXELS_PER_AXIS, VoxelMask, VoxelWorld,
};

fn demo_chunks() -> [(ChunkPos, Chunk); 2] {
    const STONE: BlockType = BlockType { key: "vs:stone" };
    const LAST: u8 = CHUNK_EDGE - 1;
    let registry = BlockRegistry::new(vec![STONE]).expect("Invalid demo block registry");
    let stone = registry.id(STONE.key).expect("Missing demo stone block");
    let cube = Some(BlockState::full(stone));

    let mut slab = VoxelMask::EMPTY;
    let mut stairs = VoxelMask::EMPTY;
    for voxel in VoxelMask::FULL.iter_filled() {
        slab.set_filled(voxel, voxel.y() < VOXELS_PER_AXIS / 2);
        stairs.set_filled(voxel, voxel.x() + voxel.y() < VOXELS_PER_AXIS);
    }

    // На плоскости X = 0 граничат ячейки с локальными X = 15 слева и X = 0 справа.
    let pos = |x, y, z| LocalBlockPos::new(x, y, z).expect("Demo block outside the chunk");
    let mut left = Chunk::new();
    left.set(pos(LAST, 1, 1), cube);
    left.set(pos(LAST, 1, 2), cube);
    left.set(pos(LAST, 2, 2), BlockState::new(stone, stairs));

    let mut right = Chunk::new();
    right.set(pos(0, 1, 1), cube);
    right.set(pos(0, 2, 1), cube);
    right.set(pos(0, 1, 2), BlockState::new(stone, slab));

    let chunk_pos = |x| ChunkPos::new(x, 0, 0).expect("Invalid demo chunk position");
    [(chunk_pos(-1), left), (chunk_pos(0), right)]
}

fn chunk_transform(pos: ChunkPos) -> Transform {
    let position = IVec3::new(pos.x(), pos.y(), pos.z());
    Transform::from_translation(position.as_vec3() * f32::from(CHUNK_EDGE))
}

pub(super) fn spawn_demo_chunks(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // До построения первого меша в мире должны быть доступны оба чанка.
    let mut world = VoxelWorld::new();
    let [left_pos, right_pos] = demo_chunks().map(|(pos, chunk)| {
        assert!(
            world.try_insert_chunk(pos, chunk).is_ok(),
            "Duplicate demo chunk at {pos:?}"
        );
        pos
    });

    // Цветом выделяем границу чанков. Все блоки в обоих чанках — камень.
    let green = Color::srgb_u8(0x34, 0xD3, 0x99);
    let amber = Color::srgb_u8(0xFB, 0xBF, 0x24);
    for (pos, base_color) in [(left_pos, green), (right_pos, amber)] {
        let chunk = world.get_chunk(pos).expect("Missing demo chunk");
        let neighbors = meshing::ChunkNeighbors::from_world(&world, pos);
        let Some(data) = meshing::opaque_chunk(chunk, &neighbors) else {
            continue;
        };
        commands.spawn((
            Mesh3d(meshes.add(data)),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color,
                perceptual_roughness: 0.8,
                ..Default::default()
            })),
            chunk_transform(pos),
        ));
    }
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
    use super::{Assets, Mesh, Mesh3d, MeshMaterial3d, StandardMaterial, Vec3, spawn_demo_chunks};
    use bevy::{
        camera::primitives::MeshAabb,
        prelude::{App, GlobalTransform, Startup, TransformPlugin},
    };

    #[test]
    fn demo_chunks_meet_at_x_zero_with_distinct_materials() {
        let mut app = App::new();
        app.add_plugins(TransformPlugin)
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_systems(Startup, spawn_demo_chunks);
        app.update();

        let world = app.world_mut();
        let mut query =
            world.query::<(&Mesh3d, &MeshMaterial3d<StandardMaterial>, &GlobalTransform)>();
        let mut chunks = query.iter(world).collect::<Vec<_>>();
        assert_eq!(chunks.len(), 2);
        chunks.sort_by(|(.., a), (.., b)| a.translation().x.total_cmp(&b.translation().x));
        let (left, left_material, left_transform) = chunks[0];
        let (right, right_material, right_transform) = chunks[1];
        assert_ne!(left.0, right.0);
        let materials = world.resource::<Assets<StandardMaterial>>();
        assert_ne!(
            materials.get(&left_material.0).unwrap().base_color,
            materials.get(&right_material.0).unwrap().base_color
        );

        let meshes = world.resource::<Assets<Mesh>>();
        // Слева открыты половина грани куба над плитой и торец нижней ступени,
        // справа — целая грань верхнего куба.
        for (handle, transform, min_x, expected_area) in [
            (left, left_transform, -1.0, 0.75),
            (right, right_transform, 0.0, 1.0),
        ] {
            let mesh = meshes
                .get(&handle.0)
                .unwrap()
                .clone()
                .transformed_by(transform.compute_transform());
            let bounds = mesh.get_aabb().expect("Missing chunk bounds");
            assert_eq!(Vec3::from(bounds.min()), Vec3::new(min_x, 1.0, 1.0));
            assert_eq!(Vec3::from(bounds.max()), Vec3::new(min_x + 1.0, 3.0, 3.0));
            assert_eq!(area_on_shared_plane(&mesh), expected_area);
        }
    }

    fn area_on_shared_plane(mesh: &Mesh) -> f32 {
        mesh.triangles()
            .unwrap()
            .filter(|triangle| triangle.vertices.iter().all(|p| p.x == 0.0))
            .map(|triangle| {
                let [a, b, c] = triangle.vertices;
                (b - a).cross(c - a).length() * 0.5
            })
            .sum()
    }
}
