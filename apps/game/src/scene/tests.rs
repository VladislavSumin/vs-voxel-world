use super::{
    BlockTypes, DEMO_HEIGHT_FIELD, DEMO_WORLD_ID, LOAD_RADIUS, STONE, VoxelScenePlugin, chunk_at,
    chunk_meshes::{ChunkMeshEntities, ChunkMeshQueue, enqueue_chunk_meshes},
    initial_camera_transform,
};
use crate::{
    camera::{CameraControlPlugin, ControlledCamera},
    window::window_plugin,
};
use bevy::{
    asset::{AssetApp, AssetEvent, AssetEventSystems, AssetId, AssetPlugin},
    camera::{primitives::Aabb, visibility::calculate_bounds},
    ecs::system::RunSystemOnce,
    input::InputPlugin,
    platform::collections::HashSet,
    prelude::{
        App, Assets, DetectChanges, Entity, GlobalTransform, IntoScheduleConfigs, Mesh, Mesh3d,
        MeshMaterial3d, Messages, PostStartup, PostUpdate, Ref, Single, StandardMaterial,
        TaskPoolPlugin, Transform, TransformPlugin, Vec3, With,
    },
    time::TimePlugin,
};
use std::time::{Duration, Instant};
use vs_world::{
    BlockPos, BlockState, CHUNK_EDGE, Chunk, ChunkPos, LocalBlockPos, VoxelWorld, WorldId,
};
use vs_world_streaming::{ChunkChanges, ChunkLoadAnchor, ChunkLoadQueue, LoadedWorlds};

#[test]
fn chunk_at_floors_coordinates_at_chunk_boundaries() {
    for (point, expected) in [
        (Vec3::new(-16.01, -16.0, -0.01), [-2, -1, -1]),
        (Vec3::new(0.0, 15.99, 16.0), [0, 0, 1]),
        (Vec3::new(31.9, -32.01, 48.0), [1, -3, 3]),
    ] {
        let pos = chunk_at(point).unwrap();
        assert_eq!([pos.x(), pos.y(), pos.z()], expected, "{point}");
    }
}

#[test]
fn chunk_at_rejects_invalid_coordinates_before_integer_conversion() {
    let min = i32::MIN as f32;
    let end = i32::MAX as f32;
    assert!(chunk_at(Vec3::new(min, 0.0, end.next_down())).is_some());
    for point in [
        Vec3::new(min.next_down(), 0.0, 0.0),
        Vec3::new(0.0, end, 0.0),
        Vec3::new(0.0, 0.0, f32::NAN),
        Vec3::splat(f32::INFINITY),
        Vec3::splat(f32::NEG_INFINITY),
    ] {
        assert_eq!(chunk_at(point), None, "{point}");
    }
}

pub(super) fn scene_app() -> App {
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

/// Вызываем после кадра, в котором изменился якорь или пришли сообщения загрузчика.
fn finish_loading(app: &mut App) {
    finish_loading_with(app, |_| {});
}

fn finish_loading_with(app: &mut App, mut check_frame: impl FnMut(&App)) {
    let start = Instant::now();
    loop {
        check_frame(app);
        if app.world().resource::<ChunkLoadQueue>().is_empty()
            && app.world().resource::<ChunkMeshQueue>().is_empty()
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "Chunk loading or meshing timed out"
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

fn single_block_chunk(block: BlockState, x: u8) -> Chunk {
    let mut chunk = Chunk::new();
    chunk.set(LocalBlockPos::new(x, 1, 1).unwrap(), Some(block));
    chunk
}

// Подменяем только загрузчик. До следующего app.update() можно отправить несколько сообщений.
pub(super) fn change_demo_chunks(
    app: &mut App,
    loaded: Vec<(ChunkPos, Chunk)>,
    unloaded: Vec<ChunkPos>,
) {
    let mut worlds = app.world_mut().resource_mut::<LoadedWorlds>();
    let world = &mut worlds[DEMO_WORLD_ID];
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
    app.world_mut().write_message(changes).unwrap();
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
    app.update();
    finish_loading(&mut app);
    assert!(app.world().resource::<ChunkMeshEntities>().is_empty());

    // Сначала видна только плоскость X = 16. Верхняя грань расширит границы до X = 0.
    change_demo_chunks(&mut app, vec![(right, Chunk::new())], vec![]);
    app.update();
    finish_loading(&mut app);
    let (entity, mesh) = chunk_mesh(&app, DEMO_WORLD_ID, pos);
    let edge = f32::from(CHUNK_EDGE);
    assert_eq!(app.world().get::<Aabb>(entity).unwrap().min().x, edge);

    change_demo_chunks(&mut app, vec![(above, Chunk::new())], vec![]);
    app.update();
    finish_loading(&mut app);
    assert_eq!(chunk_mesh(&app, DEMO_WORLD_ID, pos), (entity, mesh));
    assert_eq!(app.world().get::<Aabb>(entity).unwrap().min().x, 0.0);

    change_demo_chunks(&mut app, vec![], vec![right, above]);
    app.update();
    finish_loading(&mut app);
    assert!(app.world().resource::<ChunkMeshEntities>().is_empty());
    assert!(app.world().get_entity(entity).is_err());
    // Освобождение последнего Handle<Mesh> Bevy обрабатывает в следующем PreUpdate.
    app.update();
    assert!(!app.world().resource::<Assets<Mesh>>().contains(mesh));
}

#[test]
fn queued_mesh_uses_current_blocks_without_new_streaming_messages() {
    let mut app = scene_app();
    app.update();
    let block = BlockPos::new(1, 1, 1);
    let (pos, _) = block.split();
    change_demo_chunks(&mut app, vec![(pos, Chunk::new())], vec![]);

    // В очереди остаётся запрос на пустой чанк, а сообщение загрузчика уже недоступно.
    let world = app.world_mut();
    world.run_system_once(enqueue_chunk_meshes).unwrap();
    world.resource_mut::<Messages<ChunkChanges>>().clear();

    let stone = BlockState::full(world.resource::<BlockTypes>().id(STONE.key).unwrap());
    world.resource_mut::<LoadedWorlds>()[DEMO_WORLD_ID]
        .set_block(block, Some(stone))
        .unwrap();
    app.update();
    assert!(app.world().resource::<ChunkMeshEntities>().is_empty());
    finish_loading(&mut app);
    let entities = app.world().resource::<ChunkMeshEntities>();
    assert!(entities.contains_key(&(DEMO_WORLD_ID, pos)));
}

#[test]
fn same_frame_changes_update_each_mesh_once_from_the_final_world() {
    let mut app = scene_app();
    app.add_systems(PostUpdate, calculate_bounds.after(AssetEventSystems));
    app.update();
    let stone = BlockState::full(app.world().resource::<BlockTypes>().id(STONE.key).unwrap());
    let chunk = |x| single_block_chunk(stone, x);
    let [removed, reloaded, temporary, added] =
        [-2, 0, 1, 3].map(|x| ChunkPos::new(x, 0, 0).unwrap());
    change_demo_chunks(
        &mut app,
        vec![(removed, chunk(1)), (reloaded, chunk(1))],
        vec![],
    );
    app.update();
    finish_loading(&mut app);
    let (entity, mesh) = chunk_mesh(&app, DEMO_WORLD_ID, reloaded);

    // Один чанк исчезнет и вернётся с другим блоком, другой появится лишь между сообщениями.
    change_demo_chunks(
        &mut app,
        vec![(temporary, chunk(1))],
        vec![removed, reloaded],
    );
    change_demo_chunks(
        &mut app,
        vec![(reloaded, chunk(4)), (added, chunk(1))],
        vec![temporary],
    );
    app.update();

    // Событие изменения меша может прийти раньше, чем завершится последняя задача.
    let mut updates = 0;
    finish_loading_with(&mut app, |app| {
        updates += app
            .world()
            .resource::<Messages<AssetEvent<Mesh>>>()
            .iter_current_update_messages()
            .filter(|event| event.is_modified(mesh))
            .count();
    });
    let entities = app.world().resource::<ChunkMeshEntities>();
    assert!(!entities.contains_key(&(DEMO_WORLD_ID, removed)));
    assert!(!entities.contains_key(&(DEMO_WORLD_ID, temporary)));
    assert!(entities.contains_key(&(DEMO_WORLD_ID, added)));
    assert_eq!(chunk_mesh(&app, DEMO_WORLD_ID, reloaded), (entity, mesh));
    assert_eq!(app.world().get::<Aabb>(entity).unwrap().min().x, 4.0);
    assert_eq!(updates, 1);
}

#[test]
fn stale_results_neither_restore_an_unloaded_mesh_nor_delete_a_reloaded_one() {
    let mut app = scene_app();
    app.add_systems(PostUpdate, calculate_bounds.after(AssetEventSystems));
    app.update();
    let stone = BlockState::full(app.world().resource::<BlockTypes>().id(STONE.key).unwrap());
    let chunk = |x| single_block_chunk(stone, x);
    let [removed, reloaded] = [0, 2].map(|x| ChunkPos::new(x, 0, 0).unwrap());
    change_demo_chunks(&mut app, vec![(reloaded, chunk(1))], vec![]);
    app.update();
    finish_loading(&mut app);
    let (entity, mesh) = chunk_mesh(&app, DEMO_WORLD_ID, reloaded);

    // Обе задачи ещё не опрошены. Для removed будет геометрия, для reloaded — None.
    change_demo_chunks(
        &mut app,
        vec![(removed, chunk(1)), (reloaded, Chunk::new())],
        vec![reloaded],
    );
    app.update();
    assert_eq!(chunk_mesh(&app, DEMO_WORLD_ID, reloaded), (entity, mesh));

    // До первого опроса обеих задач меняем состояние чанков на противоположное.
    change_demo_chunks(
        &mut app,
        vec![(reloaded, chunk(4))],
        vec![removed, reloaded],
    );
    app.update();
    finish_loading_with(&mut app, |app| {
        let entities = app.world().resource::<ChunkMeshEntities>();
        assert!(!entities.contains_key(&(DEMO_WORLD_ID, removed)));
        assert_eq!(chunk_mesh(app, DEMO_WORLD_ID, reloaded), (entity, mesh));
    });
    assert_eq!(app.world().get::<Aabb>(entity).unwrap().min().x, 4.0);
}

#[test]
fn editing_a_chunk_before_its_empty_result_arrives_preserves_the_visible_mesh() {
    let mut app = scene_app();
    app.add_systems(PostUpdate, calculate_bounds.after(AssetEventSystems));
    app.update();
    let stone = BlockState::full(app.world().resource::<BlockTypes>().id(STONE.key).unwrap());
    let block = BlockPos::new(4, 1, 1);
    let (pos, _) = block.split();
    change_demo_chunks(&mut app, vec![(pos, single_block_chunk(stone, 1))], vec![]);
    app.update();
    finish_loading(&mut app);
    let (entity, mesh) = chunk_mesh(&app, DEMO_WORLD_ID, pos);

    // Снимок пустого чанка уже у задачи. До первого опроса меняем мир без ChunkChanges.
    change_demo_chunks(&mut app, vec![(pos, Chunk::new())], vec![pos]);
    app.update();
    app.world_mut().resource_mut::<LoadedWorlds>()[DEMO_WORLD_ID]
        .set_block(block, Some(stone))
        .unwrap();

    finish_loading_with(&mut app, |app| {
        assert_eq!(chunk_mesh(app, DEMO_WORLD_ID, pos), (entity, mesh));
    });
    assert_eq!(app.world().get::<Aabb>(entity).unwrap().min().x, 4.0);
}

#[test]
fn editing_a_neighbor_during_meshing_never_exposes_the_shared_face() {
    let mut app = scene_app();
    app.update();
    let stone = BlockState::full(app.world().resource::<BlockTypes>().id(STONE.key).unwrap());
    let center = ChunkPos::new(0, 0, 0).unwrap();
    let adjacent = BlockPos::new(-1, 1, 1);
    let (left, _) = adjacent.split();
    change_demo_chunks(
        &mut app,
        vec![(center, single_block_chunk(stone, 0)), (left, Chunk::new())],
        vec![],
    );
    app.update();

    // Сосед закрыл грань на X = 0. Версия центрального чанка осталась прежней.
    app.world_mut().resource_mut::<LoadedWorlds>()[DEMO_WORLD_ID]
        .set_block(adjacent, Some(stone))
        .unwrap();
    let address = (DEMO_WORLD_ID, center);
    finish_loading_with(&mut app, |app| {
        let world = app.world();
        if let Some(&entity) = world.resource::<ChunkMeshEntities>().get(&address) {
            let handle = &world.get::<Mesh3d>(entity).unwrap().0;
            let mesh = world.resource::<Assets<Mesh>>().get(handle).unwrap();
            let mut triangles = mesh.triangles().unwrap();
            assert!(!triangles.any(|triangle| triangle.vertices.iter().all(|p| p.x == 0.0)));
        }
    });
    assert!(
        app.world()
            .resource::<ChunkMeshEntities>()
            .contains_key(&address)
    );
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
    let world = &mut worlds[DEMO_WORLD_ID];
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
    let world = &worlds[DEMO_WORLD_ID];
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
        let world = &worlds[DEMO_WORLD_ID];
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
    let previous = &worlds[DEMO_WORLD_ID];
    let current = &worlds[other];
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
        assert!(worlds[DEMO_WORLD_ID].get_chunk(pos).is_none());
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
