use bevy::prelude::{
    App, Commands, IntoScheduleConfigs, MessageReader, Res, ResMut, Resource, TaskPoolPlugin,
    Update, run_once,
};
use std::time::{Duration, Instant};
use vs_world::{BlockRegistry, BlockType, ChunkPos, VoxelWorld, WorldId};
use vs_world_streaming::{
    ChunkChanges, ChunkLoadAnchor, ChunkLoadQueue, ChunkStreamingPlugin, ChunkStreamingSystems,
    LoadedWorlds,
};
use vs_worldgen::{HeightField, TerrainGenerator};

#[derive(Resource, Default)]
struct ReceivedChunks(Vec<(WorldId, ChunkPos)>);

fn read_changes(
    mut changes: MessageReader<ChunkChanges>,
    worlds: Res<LoadedWorlds>,
    mut received: ResMut<ReceivedChunks>,
) {
    for change in changes.read() {
        for &pos in &change.loaded {
            assert!(worlds[change.loaded_world].get_chunk(pos).is_some());
            received.0.push((change.loaded_world, pos));
        }
    }
}

#[test]
fn standalone_plugin_applies_anchor_commands_and_publishes_chunks_in_their_load_frame() {
    let id = WorldId::new(7).unwrap();
    let anchor = ChunkLoadAnchor::around(id, ChunkPos::new(-1, 0, 2).unwrap(), 0);
    let registry = BlockRegistry::new(vec![BlockType { key: "test:rock" }]).unwrap();
    let generator = TerrainGenerator {
        ground: registry.id("test:rock").unwrap(),
        height_field: HeightField { seed: 13 },
    };
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        ChunkStreamingPlugin { generator },
    ))
    .init_resource::<ReceivedChunks>()
    .add_systems(
        Update,
        (move |mut commands: Commands| {
            commands.spawn(anchor);
        })
        .run_if(run_once)
        .before(ChunkStreamingSystems),
    )
    .add_systems(Update, read_changes.after(ChunkStreamingSystems));
    let mut worlds = app.world_mut().resource_mut::<LoadedWorlds>();
    assert!(worlds.try_insert(id, VoxelWorld::new()).is_ok());

    app.update();
    assert!(!app.world().resource::<ChunkLoadQueue>().is_empty());
    let start = Instant::now();
    while !app.world().resource::<ChunkLoadQueue>().is_empty() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "Chunk loading timed out"
        );
        app.update();
        std::thread::yield_now();
    }

    // Не запускаем лишний кадр. Читатель уже должен видеть всю колонну.
    let received = &app.world().resource::<ReceivedChunks>().0;
    assert_eq!(received.len(), anchor.positions().count());
    assert!(anchor.positions().all(|pos| received.contains(&(id, pos))));
}
