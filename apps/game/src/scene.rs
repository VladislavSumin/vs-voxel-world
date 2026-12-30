mod load_area;

use crate::{
    camera::{CameraControlSystems, ControlledCamera},
    meshing,
};
use bevy::{
    platform::collections::{HashMap, hash_map::Entry},
    prelude::{
        App, Assets, Color, Commands, Deref, DerefMut, DirectionalLight, Entity,
        GlobalAmbientLight, Handle, IVec3, In, IntoScheduleConfigs, IntoSystem, Mesh, Mesh3d,
        MeshMaterial3d, Plugin, Res, ResMut, Resource, Single, StandardMaterial, Startup,
        Transform, Update, Vec3, With,
    },
};
pub(super) use load_area::chunk_at;
use load_area::{ChunkChanges, ChunkLoadArea};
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

#[derive(Resource, Deref)]
struct ChunkMaterials([Handle<StandardMaterial>; 2]);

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

fn chunk_transform(pos: ChunkPos) -> Transform {
    let position = IVec3::new(pos.x(), pos.y(), pos.z());
    Transform::from_translation(position.as_vec3() * f32::from(CHUNK_EDGE))
}

fn setup_demo_world(mut worlds: ResMut<LoadedWorlds>) {
    assert!(
        worlds.try_insert(DEMO_WORLD_ID, VoxelWorld::new()).is_ok(),
        "Duplicate demo world ID {DEMO_WORLD_ID:?}"
    );
}

fn setup_chunk_materials(mut commands: Commands, mut materials: ResMut<Assets<StandardMaterial>>) {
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

fn sync_world_chunks(
    mut commands: Commands,
    camera: Single<&Transform, With<ControlledCamera>>,
    previous: Option<Res<ChunkLoadArea>>,
    blocks: Res<BlockTypes>,
    mut worlds: ResMut<LoadedWorlds>,
) -> Option<ChunkChanges> {
    let Some(center) = chunk_at(camera.translation) else {
        // В полёте сохраняем последнюю корректную область до возвращения камеры.
        assert!(
            previous.is_some(),
            "Initial camera position outside the world grid"
        );
        return None;
    };
    let current = ChunkLoadArea::around(center, LOAD_RADIUS);
    let changes = current.changes_from(previous.map(|area| *area))?;

    let world = worlds.get_mut(DEMO_WORLD_ID).expect("Missing demo world");
    for &pos in &changes.unloaded {
        assert!(
            world.remove_chunk(pos).is_some(),
            "Missing demo chunk at {pos:?}"
        );
    }

    let generator = TerrainGenerator {
        ground: blocks.id(STONE.key).expect("Missing demo stone block"),
        height_field: DEMO_HEIGHT_FIELD,
    };
    // Загружаем все новые чанки до построения мешей, чтобы порядок генерации не влиял на грани.
    for &pos in &changes.loaded {
        let chunk = generator.generate(pos);
        assert!(
            world.try_insert_chunk(pos, chunk).is_ok(),
            "Duplicate demo chunk at {pos:?}"
        );
    }
    commands.insert_resource(current);
    Some(changes)
}

fn sync_chunk_meshes(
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
        if let Some(entity) = entities.remove(&(DEMO_WORLD_ID, pos)) {
            commands.entity(entity).despawn();
        }
    }

    let world = worlds.get(DEMO_WORLD_ID).expect("Missing demo world");
    for pos in changes.loaded {
        let chunk = world.get_chunk(pos).expect("Missing demo chunk");
        let neighbors = meshing::ChunkNeighbors::from_world(world, pos);
        let Some(data) = meshing::opaque_chunk(chunk, &neighbors) else {
            continue;
        };
        let address = (DEMO_WORLD_ID, pos);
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
        Mesh3d, MeshMaterial3d, StandardMaterial, VoxelScenePlugin, chunk_at,
        initial_camera_transform,
    };
    use crate::{camera::CameraControlPlugin, window::window_plugin};
    use bevy::{
        asset::{AssetApp, AssetId, AssetPlugin},
        input::InputPlugin,
        platform::collections::HashSet,
        prelude::{
            App, Entity, GlobalTransform, PostStartup, Single, Transform, TransformPlugin, Vec3,
            With,
        },
        time::TimePlugin,
    };
    use vs_world::BlockPos;

    fn demo_app() -> App {
        let mut app = App::new();
        app.add_plugins((
            window_plugin(),
            TimePlugin,
            InputPlugin,
            TransformPlugin,
            AssetPlugin::default(),
        ))
        .init_asset::<Mesh>()
        .init_asset::<StandardMaterial>()
        .add_plugins((VoxelScenePlugin, CameraControlPlugin));
        app
    }

    fn fly_to(app: &mut App, position: Vec3) {
        let world = app.world_mut();
        world
            .query_filtered::<&mut Transform, With<ControlledCamera>>()
            .single_mut(world)
            .unwrap()
            .translation = position;
        app.update();
    }

    fn surface_block(x: i32, z: i32) -> BlockPos {
        let height = i32::from(DEMO_HEIGHT_FIELD.height_at(x, z));
        BlockPos::new(x, height - 1, z)
    }

    // Храним только идентификаторы, чтобы сам тест не удерживал меш после выгрузки.
    fn chunk_mesh(app: &App, pos: ChunkPos) -> (Entity, AssetId<Mesh>) {
        let world = app.world();
        let entity = world.resource::<ChunkMeshEntities>()[&(DEMO_WORLD_ID, pos)];
        (entity, world.get::<Mesh3d>(entity).unwrap().0.id())
    }

    #[test]
    fn moving_the_camera_preserves_edits_and_meshes_in_the_overlap() {
        let mut app = demo_app();
        // Меняем стартовую позицию до расчёта области, чтобы отличить чтение
        // реального Transform от повторного вызова initial_camera_transform().
        app.add_systems(
            PostStartup,
            |mut camera: Single<&mut Transform, With<ControlledCamera>>| {
                camera.translation = Vec3::new(-16.25, 200.0, 32.25);
            },
        );
        app.update();
        let area = ChunkLoadArea::around(ChunkPos::new(-2, 12, 2).unwrap(), LOAD_RADIUS);
        assert_eq!(*app.world().resource::<ChunkLoadArea>(), area);
        let pos = surface_block(-17, 32);
        let (chunk, _) = pos.split();
        let mesh = chunk_mesh(&app, chunk);
        let mut worlds = app.world_mut().resource_mut::<LoadedWorlds>();
        let world = worlds.get_mut(DEMO_WORLD_ID).unwrap();
        let stone = world.get_block(pos).unwrap().unwrap();
        world.set_block(pos, None).unwrap();

        fly_to(&mut app, Vec3::new(-17.0, 300.0, 33.0));
        assert_eq!(*app.world().resource::<ChunkLoadArea>(), area);
        fly_to(&mut app, Vec3::new(i32::MAX as f32, 300.0, 33.0));
        assert_eq!(*app.world().resource::<ChunkLoadArea>(), area);

        fly_to(&mut app, Vec3::new(-16.0, 300.0, 33.0));
        let shifted = ChunkLoadArea::around(ChunkPos::new(-1, 18, 2).unwrap(), LOAD_RADIUS);
        assert_eq!(*app.world().resource::<ChunkLoadArea>(), shifted);
        assert_eq!(chunk_mesh(&app, chunk), mesh);
        let blocks = app.world().resource::<BlockTypes>();
        assert_eq!(blocks.get(stone.block_type()).unwrap().key, "vs:stone");
        let worlds = app.world().resource::<LoadedWorlds>();
        let world = worlds.get(DEMO_WORLD_ID).unwrap();
        assert_eq!(world.get_block(pos), Ok(None));
        for chunk_pos in shifted.positions() {
            assert!(world.get_chunk(chunk_pos).is_some(), "{chunk_pos:?}");
        }
    }

    #[test]
    fn flying_back_and_forth_unloads_chunks_and_reuses_materials() {
        let mut app = demo_app();
        app.update();
        let start = initial_camera_transform().translation;
        let shifted = start + Vec3::X * f32::from(CHUNK_EDGE);
        let center = chunk_at(start).unwrap();
        let edge = i32::from(CHUNK_EDGE);
        let left = center.x() - i32::from(LOAD_RADIUS);
        let right = center.x() + i32::from(LOAD_RADIUS) + 1;
        let palette: HashSet<_> = app
            .world()
            .resource::<Assets<StandardMaterial>>()
            .ids()
            .collect();

        for (destination, leaving_x) in [(shifted, left), (start, right)].repeat(2) {
            let (pos, _) = surface_block(leaving_x * edge, center.z() * edge).split();
            let (entity, mesh) = chunk_mesh(&app, pos);

            fly_to(&mut app, destination);
            let world = app.world();
            let worlds = world.resource::<LoadedWorlds>();
            let entities = world.resource::<ChunkMeshEntities>();
            assert!(worlds.get(DEMO_WORLD_ID).unwrap().get_chunk(pos).is_none());
            assert!(!entities.contains_key(&(DEMO_WORLD_ID, pos)));
            assert!(world.get_entity(entity).is_err());

            // Bevy обрабатывает освобождение последнего Handle<Mesh> в следующем PreUpdate.
            app.update();
            let world = app.world();
            let meshes = world.resource::<Assets<Mesh>>();
            assert!(!meshes.contains(mesh));
            assert_eq!(meshes.len(), world.resource::<ChunkMeshEntities>().len());
            let materials = world.resource::<Assets<StandardMaterial>>();
            assert_eq!(materials.ids().collect::<HashSet<_>>(), palette);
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
