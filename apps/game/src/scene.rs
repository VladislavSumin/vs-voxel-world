mod load_area;

use crate::{camera::ControlledCamera, meshing};
use bevy::{
    platform::collections::{HashMap, hash_map::Entry},
    prelude::{
        App, Assets, Color, Commands, Deref, DerefMut, DirectionalLight, Entity,
        GlobalAmbientLight, IVec3, IntoScheduleConfigs, Mesh, Mesh3d, MeshMaterial3d, Plugin,
        PostStartup, Res, ResMut, Resource, Single, StandardMaterial, Startup, Transform, Vec3,
        With,
    },
};
use load_area::ChunkLoadArea;
pub(super) use load_area::chunk_at;
use vs_world::{BlockRegistry, BlockType, CHUNK_EDGE, ChunkPos, VoxelWorld, VoxelWorlds, WorldId};
use vs_worldgen::{HeightField, TerrainGenerator};

const STONE: BlockType = BlockType { key: "vs:stone" };
const DEMO_WORLD_ID: WorldId = WorldId::new(1).expect("Invalid demo world ID");
const DEMO_HEIGHT_FIELD: HeightField = HeightField { seed: 42 };
const LOAD_RADIUS: u16 = 6;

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
            .add_systems(Startup, setup_lighting)
            .add_systems(
                PostStartup,
                (init_load_area, generate_demo_world, spawn_demo_meshes).chain(),
            );
    }
}

pub(super) fn initial_camera_transform() -> Transform {
    let half_edge = f32::from(CHUNK_EDGE) * 0.5;
    let center = Vec3::new(half_edge, 128.0, half_edge);
    Transform::from_translation(center + Vec3::new(64.0, 72.0, 64.0)).looking_at(center, Vec3::Y)
}

fn init_load_area(mut commands: Commands, camera: Single<&Transform, With<ControlledCamera>>) {
    let center =
        chunk_at(camera.translation).expect("Initial camera position outside the world grid");
    commands.insert_resource(ChunkLoadArea::around(center, LOAD_RADIUS));
}

fn chunk_transform(pos: ChunkPos) -> Transform {
    let position = IVec3::new(pos.x(), pos.y(), pos.z());
    Transform::from_translation(position.as_vec3() * f32::from(CHUNK_EDGE))
}

fn generate_demo_world(
    area: Res<ChunkLoadArea>,
    blocks: Res<BlockTypes>,
    mut worlds: ResMut<LoadedWorlds>,
) {
    let generator = TerrainGenerator {
        ground: blocks.id(STONE.key).expect("Missing demo stone block"),
        height_field: DEMO_HEIGHT_FIELD,
    };

    // Сначала загружаем весь участок, чтобы меши не зависели от порядка генерации.
    let mut world = VoxelWorld::new();
    for pos in area.positions() {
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
    area: Res<ChunkLoadArea>,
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

    for pos in area.positions() {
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
        Assets, BlockTypes, CHUNK_EDGE, ChunkLoadArea, ChunkMeshEntities, ChunkPos,
        ControlledCamera, DEMO_HEIGHT_FIELD, DEMO_WORLD_ID, LOAD_RADIUS, LoadedWorlds, Mesh,
        Mesh3d, MeshMaterial3d, StandardMaterial, VoxelScenePlugin, chunk_at, init_load_area,
        initial_camera_transform,
    };
    use crate::{camera::CameraControlPlugin, window::window_plugin};
    use bevy::{
        input::InputPlugin,
        prelude::{
            App, GlobalTransform, IntoScheduleConfigs, PostStartup, Single, Transform,
            TransformPlugin, Vec3, With,
        },
        time::TimePlugin,
    };
    use vs_world::BlockPos;

    fn demo_app() -> App {
        let mut app = App::new();
        app.add_plugins((window_plugin(), TimePlugin, InputPlugin, TransformPlugin))
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_plugins((VoxelScenePlugin, CameraControlPlugin));
        app
    }

    #[test]
    fn demo_world_loads_around_the_camera_and_preserves_edits_across_frames() {
        let mut app = demo_app();
        // Меняем стартовую позицию до расчёта области, чтобы отличить чтение
        // реального Transform от повторного вызова initial_camera_transform().
        app.add_systems(
            PostStartup,
            (|mut camera: Single<&mut Transform, With<ControlledCamera>>| {
                camera.translation = Vec3::new(-16.25, 200.0, 32.25);
            })
            .before(init_load_area),
        );
        app.update();
        let area = ChunkLoadArea::around(ChunkPos::new(-2, 12, 2).unwrap(), LOAD_RADIUS);
        assert_eq!(*app.world().resource::<ChunkLoadArea>(), area);
        let pos = BlockPos::new(-17, 112, 32);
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
        for chunk_pos in area.positions() {
            assert!(world.get_chunk(chunk_pos).is_some(), "{chunk_pos:?}");
        }
    }

    #[test]
    fn demo_meshes_follow_the_terrain_and_alternate_materials_by_column() {
        let mut app = demo_app();
        app.update();
        let world = app.world_mut();
        let mesh_count = world.query::<&Mesh3d>().iter(world).len();
        let mut query =
            world.query::<(&Mesh3d, &MeshMaterial3d<StandardMaterial>, &GlobalTransform)>();
        let entities = world.resource::<ChunkMeshEntities>();
        assert_eq!(entities.len(), mesh_count);
        let meshes = world.resource::<Assets<Mesh>>();
        let center = chunk_at(initial_camera_transform().translation).unwrap();
        let min_x = center.x() - i32::from(LOAD_RADIUS);
        let min_z = center.z() - i32::from(LOAD_RADIUS);
        const WIDTH: usize = 2 * LOAD_RADIUS as usize + 1;
        let mut palette = [None; 2];
        let mut top_area = [[0.0; WIDTH]; WIDTH];
        let mut side_area = 0.0;
        for (&(world_id, pos), &entity) in entities.iter() {
            assert_eq!(world_id, DEMO_WORLD_ID);
            let (handle, material, transform) = query.get(world, entity).unwrap();
            let origin = transform.translation().as_ivec3();
            assert_eq!(BlockPos::new(origin.x, origin.y, origin.z).split().0, pos);
            let column = (pos.x() - min_x) as usize;
            let row = (pos.z() - min_z) as usize;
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
        assert_eq!(top_area, [[f32::from(CHUNK_EDGE).powi(2); WIDTH]; WIDTH]);
        let edge = i32::from(CHUNK_EDGE);
        assert_eq!(
            side_area,
            expected_side_area(min_x * edge, min_z * edge, WIDTH as i32 * edge)
        );

        let materials = world.resource::<Assets<StandardMaterial>>();
        let [a, b] = palette.map(|handle| materials.get(handle.unwrap()).unwrap().base_color);
        assert_ne!(a, b);
    }

    fn expected_side_area(min_x: i32, min_z: i32, width: i32) -> f32 {
        // Каждый перепад высоты даёт стенку шириной 1 м. Внешний край участка
        // граничит с незагруженными чанками, поэтому стенок там нет.
        let mut area = 0.0;
        for z in min_z..min_z + width {
            for x in min_x..min_x + width {
                let height = DEMO_HEIGHT_FIELD.height_at(x, z);
                if x > min_x {
                    area += f32::from(height.abs_diff(DEMO_HEIGHT_FIELD.height_at(x - 1, z)));
                }
                if z > min_z {
                    area += f32::from(height.abs_diff(DEMO_HEIGHT_FIELD.height_at(x, z - 1)));
                }
            }
        }
        area
    }
}
