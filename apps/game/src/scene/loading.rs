use super::{
    BlockTypes, DEMO_HEIGHT_FIELD, DEMO_WORLD_ID, LOAD_RADIUS, LoadedWorlds, STONE,
    load_area::{ChunkChanges, ChunkLoadArea, chunk_at},
};
use crate::camera::ControlledCamera;
use bevy::prelude::{Commands, Res, ResMut, Single, Transform, With};
use vs_world::VoxelWorld;
use vs_worldgen::TerrainGenerator;

pub(super) fn setup_demo_world(mut worlds: ResMut<LoadedWorlds>) {
    assert!(
        worlds.try_insert(DEMO_WORLD_ID, VoxelWorld::new()).is_ok(),
        "Duplicate demo world ID {DEMO_WORLD_ID:?}"
    );
}

pub(super) fn sync_world_chunks(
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
