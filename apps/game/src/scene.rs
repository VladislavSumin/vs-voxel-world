use crate::meshing;
use bevy::{
    platform::collections::{HashMap, hash_map::Entry},
    prelude::{
        App, Assets, Color, Commands, Deref, DerefMut, DirectionalLight, Entity,
        GlobalAmbientLight, IVec3, IntoScheduleConfigs, Mesh, Mesh3d, MeshMaterial3d, Plugin, Res,
        ResMut, Resource, StandardMaterial, Startup, Transform, Vec3,
    },
};
use vs_world::{BlockRegistry, BlockType, CHUNK_EDGE, ChunkPos, VoxelWorld, VoxelWorlds, WorldId};
use vs_worldgen::{HeightField, TerrainGenerator};

const STONE: BlockType = BlockType { key: "vs:stone" };
const DEMO_WORLD_ID: WorldId = WorldId::new(1).expect("Invalid demo world ID");
const DEMO_HEIGHT_FIELD: HeightField = HeightField { seed: 42 };

pub(super) struct VoxelScenePlugin;

#[derive(Resource, Default, Deref, DerefMut)]
struct LoadedWorlds(VoxelWorlds);

#[derive(Resource, Deref)]
struct BlockTypes(BlockRegistry);

/// Сущности отрисовки по полному адресу чанка. Чанки без видимых граней сюда не попадают.
#[derive(Resource, Default, Deref, DerefMut)]
struct ChunkMeshEntities(HashMap<(WorldId, ChunkPos), Entity>);

impl Plugin for VoxelScenePlugin {
    fn build(&self, app: &mut App) {
        let registry = BlockRegistry::new(vec![STONE]).expect("Invalid demo block registry");
        app.init_resource::<LoadedWorlds>()
            .init_resource::<ChunkMeshEntities>()
            .insert_resource(BlockTypes(registry))
            .add_systems(
                Startup,
                (
                    (generate_demo_world, spawn_demo_meshes).chain(),
                    setup_lighting,
                ),
            );
    }
}

pub(super) fn initial_camera_transform() -> Transform {
    let half_edge = f32::from(CHUNK_EDGE) * 0.5;
    let center = Vec3::new(half_edge, 128.0, half_edge);
    Transform::from_translation(center + Vec3::new(64.0, 72.0, 64.0)).looking_at(center, Vec3::Y)
}

fn demo_chunk_positions() -> impl Iterator<Item = ChunkPos> {
    // При высотах 120–136 м верхний блок грунта и воздух над ним
    // всегда попадают в два слоя чанков с индексами 7 и 8.
    let columns = (-2..=2).flat_map(|z| (-2..=2).map(move |x| (x, z)));
    columns.flat_map(|(x, z)| {
        [7, 8].map(|y| ChunkPos::new(x, y, z).expect("Invalid demo chunk position"))
    })
}

fn chunk_transform(pos: ChunkPos) -> Transform {
    let position = IVec3::new(pos.x(), pos.y(), pos.z());
    Transform::from_translation(position.as_vec3() * f32::from(CHUNK_EDGE))
}

fn generate_demo_world(blocks: Res<BlockTypes>, mut worlds: ResMut<LoadedWorlds>) {
    let generator = TerrainGenerator {
        ground: blocks.id(STONE.key).expect("Missing demo stone block"),
        height_field: DEMO_HEIGHT_FIELD,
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
    assert!(
        worlds.try_insert(DEMO_WORLD_ID, world).is_ok(),
        "Duplicate demo world ID {DEMO_WORLD_ID:?}"
    );
}

fn spawn_demo_meshes(
    worlds: Res<LoadedWorlds>,
    mut commands: Commands,
    mut entities: ResMut<ChunkMeshEntities>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let world = worlds.get(DEMO_WORLD_ID).expect("Missing demo world");

    // Оба чанка одной колонны получают один цвет. Весь грунт состоит из камня.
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
        let neighbors = meshing::ChunkNeighbors::from_world(world, pos);
        let Some(data) = meshing::opaque_chunk(chunk, &neighbors) else {
            continue;
        };
        let address = (DEMO_WORLD_ID, pos);
        let Entry::Vacant(entry) = entities.entry(address) else {
            panic!("Duplicate chunk mesh at {address:?}");
        };
        let color_index = (pos.x() + pos.z()).rem_euclid(2) as usize;
        let entity = commands
            .spawn((
                Mesh3d(meshes.add(data)),
                MeshMaterial3d(chunk_materials[color_index].clone()),
                chunk_transform(pos),
            ))
            .id();
        entry.insert(entity);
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

#[cfg(test)]
mod tests {
    use super::{
        Assets, BlockTypes, ChunkMeshEntities, DEMO_HEIGHT_FIELD, DEMO_WORLD_ID, LoadedWorlds,
        Mesh, Mesh3d, MeshMaterial3d, StandardMaterial, VoxelScenePlugin, demo_chunk_positions,
    };
    use bevy::prelude::{App, GlobalTransform, TransformPlugin};
    use vs_world::BlockPos;

    fn demo_app() -> App {
        let mut app = App::new();
        app.add_plugins(TransformPlugin)
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_plugins(VoxelScenePlugin);
        app.update();
        app
    }

    #[test]
    fn demo_world_preserves_chunks_and_edits_across_frames() {
        let mut app = demo_app();
        let pos = BlockPos::new(-1, 112, 0);
        let mut worlds = app.world_mut().resource_mut::<LoadedWorlds>();
        let world = worlds.get_mut(DEMO_WORLD_ID).unwrap();
        let stone = world.get_block(pos).unwrap().unwrap();
        world.set_block(pos, None).unwrap();

        app.update();

        let blocks = app.world().resource::<BlockTypes>();
        assert_eq!(blocks.get(stone.block_type()).unwrap().key, "vs:stone");
        let worlds = app.world().resource::<LoadedWorlds>();
        let world = worlds.get(DEMO_WORLD_ID).unwrap();
        assert_eq!(world.get_block(pos), Ok(None));
        for chunk_pos in demo_chunk_positions() {
            assert!(world.get_chunk(chunk_pos).is_some(), "{chunk_pos:?}");
        }
    }

    #[test]
    fn demo_meshes_follow_the_terrain_and_alternate_materials_by_column() {
        let mut app = demo_app();
        let world = app.world_mut();
        let mesh_count = world.query::<&Mesh3d>().iter(world).len();
        let mut query =
            world.query::<(&Mesh3d, &MeshMaterial3d<StandardMaterial>, &GlobalTransform)>();
        let entities = world.resource::<ChunkMeshEntities>();
        assert_eq!(entities.len(), mesh_count);
        let meshes = world.resource::<Assets<Mesh>>();
        let mut palette = [None; 2];
        let mut top_area = [[0.0; 5]; 5];
        let mut side_area = 0.0;
        for (&(world_id, pos), &entity) in entities.iter() {
            assert_eq!(world_id, DEMO_WORLD_ID);
            let (handle, material, transform) = query.get(world, entity).unwrap();
            let origin = transform.translation().as_ivec3();
            assert_eq!(BlockPos::new(origin.x, origin.y, origin.z).split().0, pos);
            let column = (pos.x() + 2) as usize;
            let row = (pos.z() + 2) as usize;
            let expected = palette[(column + row) % 2].get_or_insert(material);
            assert_eq!(*expected, material);

            // Одна колонна может содержать меши в обоих слоях чанков.
            let mesh = meshes.get(&handle.0).unwrap();
            let mut triangles = mesh.triangles().unwrap().peekable();
            assert!(triangles.peek().is_some(), "{pos:?}");
            for triangle in triangles {
                let [a, b, c] = triangle.vertices.map(|p| transform.transform_point(p));
                let area = (b - a).cross(c - a) * 0.5;
                if area.y == 0.0 {
                    side_area += area.length();
                } else {
                    assert!(area.y > 0.0);
                    let cell = ((a + b + c) / 3.0).floor().as_ivec3();
                    let height = DEMO_HEIGHT_FIELD.height_at(cell.x, cell.z);
                    assert_eq!(a.y, f32::from(height));
                    top_area[row][column] += area.y;
                }
            }
        }
        assert_eq!(top_area, [[16.0 * 16.0; 5]; 5]);
        assert_eq!(side_area, expected_side_area());

        let materials = world.resource::<Assets<StandardMaterial>>();
        let [a, b] = palette.map(|handle| materials.get(handle.unwrap()).unwrap().base_color);
        assert_ne!(a, b);
    }

    fn expected_side_area() -> f32 {
        // Каждый перепад высоты даёт стенку шириной 1 м. Внешний край участка
        // граничит с незагруженными чанками, поэтому стенок там нет.
        let mut area = 0.0;
        for z in -32..48 {
            for x in -32..48 {
                let height = DEMO_HEIGHT_FIELD.height_at(x, z);
                if x > -32 {
                    area += f32::from(height.abs_diff(DEMO_HEIGHT_FIELD.height_at(x - 1, z)));
                }
                if z > -32 {
                    area += f32::from(height.abs_diff(DEMO_HEIGHT_FIELD.height_at(x, z - 1)));
                }
            }
        }
        area
    }
}
