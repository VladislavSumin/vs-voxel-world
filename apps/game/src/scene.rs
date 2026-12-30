use crate::meshing;
use bevy::prelude::{
    Assets, Color, Commands, DirectionalLight, GlobalAmbientLight, IVec3, Mesh, Mesh3d,
    MeshMaterial3d, ResMut, StandardMaterial, Transform, Vec3,
};
use vs_world::{BlockRegistry, BlockType, CHUNK_EDGE, ChunkPos, VoxelWorld};
use vs_worldgen::FlatGenerator;

const GROUND_HEIGHT: u16 = 128;

pub(super) fn initial_camera_transform() -> Transform {
    let half_edge = f32::from(CHUNK_EDGE) * 0.5;
    let center = Vec3::new(half_edge, f32::from(GROUND_HEIGHT), half_edge);
    Transform::from_translation(center + Vec3::new(12.0, 100.0, 36.0)).looking_at(center, Vec3::Y)
}

fn demo_chunk_positions() -> impl Iterator<Item = ChunkPos> {
    // Верхний блок грунта лежит на метр ниже поверхности. Чанк над ним
    // нужен для построения верхних граней на границе с воздухом.
    let ground_y = (i32::from(GROUND_HEIGHT) - 1) / i32::from(CHUNK_EDGE);
    let columns = (-2..=2).flat_map(|z| (-2..=2).map(move |x| (x, z)));
    columns.flat_map(move |(x, z)| {
        [ground_y, ground_y + 1]
            .map(|y| ChunkPos::new(x, y, z).expect("Invalid demo chunk position"))
    })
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
    const STONE: BlockType = BlockType { key: "vs:stone" };
    let registry = BlockRegistry::new(vec![STONE]).expect("Invalid demo block registry");
    let generator = FlatGenerator {
        ground: registry.id(STONE.key).expect("Missing demo stone block"),
        height: GROUND_HEIGHT,
    };

    // Сначала загружаем весь участок, чтобы меши не зависели от порядка генерации.
    let mut world = VoxelWorld::new();
    for pos in demo_chunk_positions() {
        let chunk = generator.generate(pos);
        assert!(
            world.try_insert_chunk(pos, chunk).is_ok(),
            "Duplicate demo chunk at {pos:?}"
        );
    }

    // Цветом выделяем границы чанков. Весь грунт состоит из камня.
    let green = Color::srgb_u8(0x34, 0xD3, 0x99);
    let amber = Color::srgb_u8(0xFB, 0xBF, 0x24);
    let chunk_materials = [green, amber].map(|base_color| {
        materials.add(StandardMaterial {
            base_color,
            perceptual_roughness: 0.8,
            ..Default::default()
        })
    });

    for pos in demo_chunk_positions() {
        let chunk = world.get_chunk(pos).expect("Missing demo chunk");
        let neighbors = meshing::ChunkNeighbors::from_world(&world, pos);
        let Some(data) = meshing::opaque_chunk(chunk, &neighbors) else {
            continue;
        };
        let color_index = (pos.x() + pos.z()).rem_euclid(2) as usize;
        commands.spawn((
            Mesh3d(meshes.add(data)),
            MeshMaterial3d(chunk_materials[color_index].clone()),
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
    fn demo_chunks_form_a_flat_surface_with_two_alternating_materials() {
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
        assert_eq!(chunks.len(), 25);
        chunks.sort_by_key(|(.., transform)| {
            let pos = transform.translation().as_ivec3();
            (pos.z, pos.x)
        });

        let materials = world.resource::<Assets<StandardMaterial>>();
        let palette = [chunks[0].1, chunks[1].1];
        let [a, b] = palette.map(|material| materials.get(material).unwrap().base_color);
        assert_ne!(a, b);

        let meshes = world.resource::<Assets<Mesh>>();
        for (index, (handle, material, transform)) in chunks.into_iter().enumerate() {
            let (column, row) = (index % 5, index / 5);
            assert_eq!(material, palette[(column + row) % 2]);

            let mesh = meshes
                .get(&handle.0)
                .unwrap()
                .clone()
                .transformed_by(transform.compute_transform());
            let x = -32.0 + column as f32 * 16.0;
            let z = -32.0 + row as f32 * 16.0;
            assert_ground_surface(&mesh, x, z);
        }
    }

    fn assert_ground_surface(mesh: &Mesh, x: f32, z: f32) {
        let bounds = mesh.get_aabb().expect("Missing chunk bounds");
        assert_eq!(Vec3::from(bounds.min()), Vec3::new(x, 128.0, z));
        assert_eq!(
            Vec3::from(bounds.max()),
            Vec3::new(x + 16.0, 128.0, z + 16.0)
        );
        let normals = mesh
            .attribute(Mesh::ATTRIBUTE_NORMAL)
            .unwrap()
            .as_float3()
            .unwrap();
        assert!(normals.iter().all(|&normal| normal == Vec3::Y.to_array()));

        // Проверяем ориентацию и площадь поверхности независимо от разбиения на грани.
        let mut area = 0.0;
        for triangle in mesh.triangles().unwrap() {
            let [a, b, c] = triangle.vertices;
            let triangle_area = (b - a).cross(c - a).y * 0.5;
            assert!(triangle_area > 0.0);
            area += triangle_area;
        }
        assert_eq!(area, 16.0 * 16.0);
    }
}
