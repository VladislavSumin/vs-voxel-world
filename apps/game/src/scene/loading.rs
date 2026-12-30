use super::{
    BlockTypes, DEMO_HEIGHT_FIELD, DEMO_WORLD_ID, LoadedWorlds, STONE,
    load_anchor::{ChunkChanges, ChunkLoadAnchor},
};
use bevy::prelude::{Changed, Local, Res, ResMut, Single};
use vs_world::VoxelWorld;
use vs_worldgen::TerrainGenerator;

pub(super) fn setup_demo_world(mut worlds: ResMut<LoadedWorlds>) {
    assert!(
        worlds.try_insert(DEMO_WORLD_ID, VoxelWorld::new()).is_ok(),
        "Duplicate demo world ID {DEMO_WORLD_ID:?}"
    );
}

/// Обслуживаем один постоянный якорь. В `Local` хранится его последнее значение,
/// для которого система уже применила все изменения к мирам.
pub(super) fn sync_world_chunks(
    anchor: Single<&ChunkLoadAnchor, Changed<ChunkLoadAnchor>>,
    mut previous: Local<Option<ChunkLoadAnchor>>,
    blocks: Res<BlockTypes>,
    mut worlds: ResMut<LoadedWorlds>,
) -> Option<ChunkChanges> {
    let current = *anchor.into_inner();
    let changes = current.changes_from(*previous)?;

    let from = changes.unloaded_world;
    let to = changes.loaded_world;
    // До выгрузки прежней области убеждаемся, что новый мир уже создан.
    if from != to {
        assert!(worlds.get(to).is_some(), "Missing world {to:?}");
    }
    let world = worlds
        .get_mut(from)
        .unwrap_or_else(|| panic!("Missing world {from:?}"));
    for &pos in &changes.unloaded {
        assert!(
            world.remove_chunk(pos).is_some(),
            "Missing chunk at {pos:?} in {from:?}"
        );
    }

    let world = worlds
        .get_mut(to)
        .unwrap_or_else(|| panic!("Missing world {to:?}"));
    let generator = TerrainGenerator {
        ground: blocks.id(STONE.key).expect("Missing demo stone block"),
        height_field: DEMO_HEIGHT_FIELD,
    };
    // Загружаем все новые чанки до построения мешей, чтобы порядок генерации не влиял на грани.
    for &pos in &changes.loaded {
        let chunk = generator.generate(pos);
        assert!(
            world.try_insert_chunk(pos, chunk).is_ok(),
            "Duplicate chunk at {pos:?} in {to:?}"
        );
    }
    *previous = Some(current);
    Some(changes)
}
