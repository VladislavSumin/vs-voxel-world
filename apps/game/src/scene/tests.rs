use super::{
    BlockTypes, DEMO_HEIGHT_FIELD, DEMO_WORLD_ID, LOAD_RADIUS, LoadedWorlds, STONE,
    VoxelScenePlugin,
    chunk_meshes::{ChunkMeshEntities, sync_chunk_meshes},
    initial_camera_transform,
    load_anchor::{ChunkLoadAnchor, chunk_at},
    loading::{ChunkChanges, ChunkLoadQueue},
};
use crate::{
    camera::{CameraControlPlugin, ControlledCamera},
    window::window_plugin,
};
use bevy::{
    asset::{AssetApp, AssetEventSystems, AssetId, AssetPlugin},
    camera::{primitives::Aabb, visibility::calculate_bounds},
    ecs::system::RunSystemOnce,
    input::InputPlugin,
    platform::collections::HashSet,
    prelude::{
        App, Assets, DetectChanges, Entity, GlobalTransform, IntoScheduleConfigs, Mesh, Mesh3d,
        MeshMaterial3d, PostStartup, PostUpdate, Ref, Single, StandardMaterial, TaskPoolPlugin,
        Transform, TransformPlugin, Vec3, With,
    },
    time::TimePlugin,
};
use std::time::{Duration, Instant};
use vs_world::{
    BlockPos, BlockState, CHUNK_EDGE, Chunk, ChunkPos, LocalBlockPos, VoxelWorld, WorldId,
};

fn scene_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        TransformPlugin,
        AssetPlugin::default(),
    ))
    .init_asset::<Mesh>()
    .init_asset::<StandardMaterial>()
    .add_plugins(VoxelScenePlugin);
    app
}

fn demo_app() -> App {
    let mut app = scene_app();
    app.add_plugins((
        window_plugin(),
        TimePlugin,
        InputPlugin,
        CameraControlPlugin,
    ));
    app
}

fn add_second_world(app: &mut App) -> WorldId {
    let id = WorldId::new(2).unwrap();
    let mut worlds = app.world_mut().resource_mut::<LoadedWorlds>();
    assert!(worlds.try_insert(id, VoxelWorld::new()).is_ok());
    id
}

fn camera_entity(app: &mut App) -> Entity {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<ControlledCamera>>()
        .single(world)
        .unwrap()
}

fn load_anchor(app: &App, entity: Entity) -> Ref<'_, ChunkLoadAnchor> {
    app.world().entity(entity).get_ref().unwrap()
}

fn fly_to(app: &mut App, position: Vec3) {
    let camera = camera_entity(app);
    app.world_mut()
        .get_mut::<Transform>(camera)
        .unwrap()
        .translation = position;
    app.update();
}

/// Вызываем после кадра, в котором изменился якорь.
fn finish_loading(app: &mut App) {
    let start = Instant::now();
    while !app.world().resource::<ChunkLoadQueue>().is_empty() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "Chunk loading timed out"
        );
        app.update();
        std::thread::yield_now();
    }
}

fn surface_block(x: i32, z: i32) -> BlockPos {
    let height = i32::from(DEMO_HEIGHT_FIELD.height_at(x, z));
    BlockPos::new(x, height - 1, z)
}

// Храним только идентификаторы, чтобы сам тест не удерживал меш после выгрузки.
fn chunk_mesh(app: &App, world_id: WorldId, pos: ChunkPos) -> (Entity, AssetId<Mesh>) {
    let world = app.world();
    let entity = world.resource::<ChunkMeshEntities>()[&(world_id, pos)];
    (entity, world.get::<Mesh3d>(entity).unwrap().0.id())
}

// Подменяем только загрузчик, чтобы задать соседей независимо от генератора рельефа.
fn change_demo_chunks(app: &mut App, loaded: Vec<(ChunkPos, Chunk)>, unloaded: Vec<ChunkPos>) {
    let mut worlds = app.world_mut().resource_mut::<LoadedWorlds>();
    let world = worlds.get_mut(DEMO_WORLD_ID).unwrap();
    for &pos in &unloaded {
        world.remove_chunk(pos).unwrap();
    }
    let mut changes = ChunkChanges {
        loaded_world: DEMO_WORLD_ID,
        loaded: Vec::new(),
        unloaded_world: DEMO_WORLD_ID,
        unloaded,
    };
    for (pos, chunk) in loaded {
        assert!(world.try_insert_chunk(pos, chunk).is_ok());
        changes.loaded.push(pos);
    }
    app.world_mut()
        .run_system_once_with(sync_chunk_meshes, Some(changes))
        .unwrap();
    app.update();
}

#[test]
fn empty_neighbors_reveal_resize_and_hide_a_solid_chunk_mesh() {
    let mut app = scene_app();
    app.add_systems(PostUpdate, calculate_bounds.after(AssetEventSystems));
    app.update();
    let pos = ChunkPos::new(0, 0, 0).unwrap();
    let right = ChunkPos::new(1, 0, 0).unwrap();
    let above = ChunkPos::new(0, 1, 0).unwrap();
    let stone = BlockState::full(app.world().resource::<BlockTypes>().id(STONE.key).unwrap());
    let mut solid = Chunk::new();
    for local in LocalBlockPos::iter_column_bases().flat_map(LocalBlockPos::iter_up) {
        solid.set(local, Some(stone));
    }

    change_demo_chunks(&mut app, vec![(pos, solid)], vec![]);
    assert!(app.world().resource::<ChunkMeshEntities>().is_empty());

    // Сначала видна только плоскость X = 16. Верхняя грань расширит границы до X = 0.
    change_demo_chunks(&mut app, vec![(right, Chunk::new())], vec![]);
    let (entity, mesh) = chunk_mesh(&app, DEMO_WORLD_ID, pos);
    let edge = f32::from(CHUNK_EDGE);
    assert_eq!(app.world().get::<Aabb>(entity).unwrap().min().x, edge);

    change_demo_chunks(&mut app, vec![(above, Chunk::new())], vec![]);
    assert_eq!(chunk_mesh(&app, DEMO_WORLD_ID, pos), (entity, mesh));
    assert_eq!(app.world().get::<Aabb>(entity).unwrap().min().x, 0.0);

    change_demo_chunks(&mut app, vec![], vec![right, above]);
    assert!(app.world().resource::<ChunkMeshEntities>().is_empty());
    assert!(app.world().get_entity(entity).is_err());
    assert!(!app.world().resource::<Assets<Mesh>>().contains(mesh));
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
    let camera = camera_entity(&mut app);
    let center = ChunkPos::new(-2, 12, 2).unwrap();
    let initial = ChunkLoadAnchor::around(DEMO_WORLD_ID, center, LOAD_RADIUS);
    assert_eq!(*load_anchor(&app, camera), initial);
    let changed_at = load_anchor(&app, camera).last_changed();
    finish_loading(&mut app);
    let pos = surface_block(-17, 32);
    let (chunk, _) = pos.split();
    let mesh = chunk_mesh(&app, DEMO_WORLD_ID, chunk);
    let mut worlds = app.world_mut().resource_mut::<LoadedWorlds>();
    let world = worlds.get_mut(DEMO_WORLD_ID).unwrap();
    let stone = world.get_block(pos).unwrap().unwrap();
    world.set_block(pos, None).unwrap();

    app.world_mut()
        .get_mut::<Transform>(camera)
        .unwrap()
        .rotate_y(0.25);
    app.update();
    assert_eq!(load_anchor(&app, camera).last_changed(), changed_at);
    fly_to(&mut app, Vec3::new(-17.0, 300.0, 33.0));
    assert_eq!(load_anchor(&app, camera).last_changed(), changed_at);
    fly_to(&mut app, Vec3::new(i32::MAX as f32, 300.0, 33.0));
    assert_eq!(load_anchor(&app, camera).last_changed(), changed_at);

    fly_to(&mut app, Vec3::new(-16.0, 300.0, 33.0));
    let shifted = initial.with_center(ChunkPos::new(-1, 18, 2).unwrap());
    assert_eq!(*load_anchor(&app, camera), shifted);
    finish_loading(&mut app);
    assert_eq!(chunk_mesh(&app, DEMO_WORLD_ID, chunk), mesh);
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
fn changing_radius_updates_chunks_while_the_camera_is_stationary() {
    let mut app = demo_app();
    app.update();
    let camera = camera_entity(&mut app);
    let start = initial_camera_transform().translation;
    let center = chunk_at(start).unwrap();
    let next = start + Vec3::X * f32::from(CHUNK_EDGE);
    let neighbor = chunk_at(next).unwrap();
    let column = ChunkLoadAnchor::around(DEMO_WORLD_ID, neighbor, 0);

    for (radius, loaded) in [(0, false), (1, true)] {
        let anchor = ChunkLoadAnchor::around(DEMO_WORLD_ID, center, radius);
        app.world_mut().entity_mut(camera).insert(anchor);
        app.update();
        finish_loading(&mut app);

        let worlds = app.world().resource::<LoadedWorlds>();
        let world = worlds.get(DEMO_WORLD_ID).unwrap();
        for pos in column.positions() {
            assert_eq!(world.get_chunk(pos).is_some(), loaded, "{pos:?}");
        }
    }

    // В том же кадре меняем мир и перемещаем камеру. Меняется только центр нового якоря.
    let other = add_second_world(&mut app);
    app.world_mut()
        .entity_mut(camera)
        .insert(ChunkLoadAnchor::around(other, center, 1));
    fly_to(&mut app, next);
    assert_eq!(
        *load_anchor(&app, camera),
        ChunkLoadAnchor::around(other, neighbor, 1)
    );
}

#[test]
fn teleport_discards_unapplied_results_and_loads_only_the_destination() {
    let mut app = scene_app();
    let start = ChunkLoadAnchor::around(DEMO_WORLD_ID, ChunkPos::new(0, 0, 0).unwrap(), 2);
    let center = ChunkPos::new(-12, 0, 3).unwrap();
    let destination = start.with_center(center);
    let entity = app.world_mut().spawn(start).id();
    app.update();
    assert!(!app.world().resource::<ChunkLoadQueue>().is_empty());

    app.world_mut().entity_mut(entity).insert(destination);
    app.update();
    finish_loading(&mut app);
    let worlds = app.world().resource::<LoadedWorlds>();
    let world = worlds.get(DEMO_WORLD_ID).unwrap();
    assert!(start.positions().all(|pos| world.get_chunk(pos).is_none()));
    assert!(
        destination
            .positions()
            .all(|pos| world.get_chunk(pos).is_some())
    );
}

#[test]
fn generation_preserves_a_chunk_inserted_before_the_result_is_applied() {
    let mut app = scene_app();
    let lower = ChunkPos::new(0, 7, 0).unwrap();
    let upper = ChunkPos::new(0, 8, 0).unwrap();
    app.world_mut()
        .spawn(ChunkLoadAnchor::around(DEMO_WORLD_ID, lower, 0));
    app.update();
    // Задача уже отправлена, но её результат заберём только при следующем обновлении.
    assert!(!app.world().resource::<ChunkLoadQueue>().is_empty());
    let mut worlds = app.world_mut().resource_mut::<LoadedWorlds>();
    let world = worlds.get_mut(DEMO_WORLD_ID).unwrap();
    assert!(world.try_insert_chunk(lower, Chunk::new()).is_ok());

    finish_loading(&mut app);
    let worlds = app.world().resource::<LoadedWorlds>();
    let world = worlds.get(DEMO_WORLD_ID).unwrap();
    let inserted = world.get_chunk(lower).unwrap();
    assert!(inserted.iter_blocks().next().is_none());
    assert!(world.get_chunk(upper).is_some());
}

#[test]
fn switching_worlds_mid_load_replaces_chunks_at_the_same_coordinates() {
    let mut app = scene_app();
    let other = add_second_world(&mut app);

    let (pos, _) = surface_block(-1, 16).split();
    let entity = app
        .world_mut()
        .spawn(ChunkLoadAnchor::around(DEMO_WORLD_ID, pos, 0))
        .id();
    app.update();
    finish_loading(&mut app);
    let (old_entity, old_mesh) = chunk_mesh(&app, DEMO_WORLD_ID, pos);

    // В старом мире одновременно есть загруженная колонна и задачи для соседей.
    let initial = ChunkLoadAnchor::around(DEMO_WORLD_ID, pos, 2);
    app.world_mut().entity_mut(entity).insert(initial);
    app.update();
    assert!(!app.world().resource::<ChunkLoadQueue>().is_empty());

    app.world_mut()
        .entity_mut(entity)
        .insert(ChunkLoadAnchor::around(other, pos, 2));
    app.update();
    assert!(app.world().get_entity(old_entity).is_err());
    finish_loading(&mut app);
    let (_, new_mesh) = chunk_mesh(&app, other, pos);

    let world = app.world();
    let worlds = world.resource::<LoadedWorlds>();
    let previous = worlds.get(DEMO_WORLD_ID).unwrap();
    let current = worlds.get(other).unwrap();
    let entities = world.resource::<ChunkMeshEntities>();
    for chunk in initial.positions() {
        assert!(previous.get_chunk(chunk).is_none());
        assert!(current.get_chunk(chunk).is_some());
        assert!(!entities.contains_key(&(DEMO_WORLD_ID, chunk)));
    }
    let meshes = app.world().resource::<Assets<Mesh>>();
    assert!(!meshes.contains(old_mesh));
    assert!(meshes.contains(new_mesh));
}

#[test]
fn flying_back_and_forth_unloads_chunks_and_reuses_materials() {
    let mut app = demo_app();
    app.update();
    finish_loading(&mut app);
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
        let (entity, mesh) = chunk_mesh(&app, DEMO_WORLD_ID, pos);

        fly_to(&mut app, destination);
        let world = app.world();
        let worlds = world.resource::<LoadedWorlds>();
        let entities = world.resource::<ChunkMeshEntities>();
        assert!(worlds.get(DEMO_WORLD_ID).unwrap().get_chunk(pos).is_none());
        assert!(!entities.contains_key(&(DEMO_WORLD_ID, pos)));
        assert!(world.get_entity(entity).is_err());

        finish_loading(&mut app);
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
fn demo_meshes_follow_the_terrain_and_alternate_materials_during_flight() {
    let mut app = demo_app();
    app.update();
    finish_loading(&mut app);
    let start = initial_camera_transform().translation;
    let step = Vec3::X * f32::from(CHUNK_EDGE);
    let diagonal = (Vec3::X + Vec3::Z) * f32::from(CHUNK_EDGE);
    assert_terrain_meshes(&mut app, chunk_at(start).unwrap());
    for destination in [start + step, start + step + diagonal, start] {
        fly_to(&mut app, destination);
        finish_loading(&mut app);
        assert_terrain_meshes(&mut app, chunk_at(destination).unwrap());
    }
}

fn assert_terrain_meshes(app: &mut App, center: ChunkPos) {
    let world = app.world_mut();
    let mesh_count = world.query::<&Mesh3d>().iter(world).len();
    let mut query = world.query::<(&Mesh3d, &MeshMaterial3d<StandardMaterial>, &GlobalTransform)>();
    let entities = world.resource::<ChunkMeshEntities>();
    assert_eq!(entities.len(), mesh_count);
    let meshes = world.resource::<Assets<Mesh>>();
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
