use super::{DEMO_WORLD_ID, LoadedWorlds};
use bevy::prelude::{Changed, Query, Res, ResMut, Single};
use vs_world::VoxelWorld;
use vs_world_streaming::{ChunkChanges, ChunkLoadAnchor, ChunkLoadQueue};

pub(super) fn setup_demo_world(mut worlds: ResMut<LoadedWorlds>) {
    assert!(
        worlds.try_insert(DEMO_WORLD_ID, VoxelWorld::new()).is_ok(),
        "Duplicate demo world ID {DEMO_WORLD_ID:?}"
    );
}

pub(super) fn chunk_loading_needed(
    changed: Query<(), Changed<ChunkLoadAnchor>>,
    queue: Res<ChunkLoadQueue>,
) -> bool {
    !queue.is_empty() || !changed.is_empty()
}

pub(super) fn sync_world_chunks(
    anchor: Single<&ChunkLoadAnchor>,
    mut queue: ResMut<ChunkLoadQueue>,
    mut worlds: ResMut<LoadedWorlds>,
) -> Option<ChunkChanges> {
    queue.update(*anchor.into_inner(), &mut worlds)
}
