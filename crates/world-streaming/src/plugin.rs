use crate::{ChunkChanges, ChunkLoadAnchor, ChunkLoadQueue};
use bevy::prelude::{
    App, Changed, Deref, DerefMut, IntoScheduleConfigs, MessageWriter, Plugin, Query, Res, ResMut,
    Resource, Single, SystemSet, Update,
};
use vs_world::VoxelWorlds;
use vs_worldgen::TerrainGenerator;

/// Загружает чанки вокруг одного постоянного [`ChunkLoadAnchor`] и публикует [`ChunkChanges`].
///
/// До первого обновления загрузчика приложение должно создать пул задач Bevy
/// и добавить мир якоря в [`LoadedWorlds`].
pub struct ChunkStreamingPlugin {
    /// Генератор для всех миров, между которыми перемещается якорь.
    pub generator: TerrainGenerator,
}

/// В [`Update`] меняйте якорь до этой группы, а читайте [`ChunkChanges`] после неё.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChunkStreamingSystems;

/// Хранилище [`VoxelWorlds`] в виде ресурса Bevy. Сами миры создаёт приложение.
#[derive(Resource, Default, Deref, DerefMut)]
pub struct LoadedWorlds(VoxelWorlds);

impl Plugin for ChunkStreamingPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LoadedWorlds>()
            .insert_resource(ChunkLoadQueue::new(self.generator.clone()))
            .add_message::<ChunkChanges>()
            .add_systems(
                Update,
                sync_world_chunks
                    .in_set(ChunkStreamingSystems)
                    .run_if(chunk_loading_needed),
            );
    }
}

fn chunk_loading_needed(
    changed: Query<(), Changed<ChunkLoadAnchor>>,
    queue: Res<ChunkLoadQueue>,
) -> bool {
    !queue.is_empty() || !changed.is_empty()
}

fn sync_world_chunks(
    anchor: Single<&ChunkLoadAnchor>,
    mut queue: ResMut<ChunkLoadQueue>,
    mut worlds: ResMut<LoadedWorlds>,
    mut writer: MessageWriter<ChunkChanges>,
) {
    if let Some(changes) = queue.update(*anchor.into_inner(), &mut worlds) {
        writer.write(changes);
    }
}
