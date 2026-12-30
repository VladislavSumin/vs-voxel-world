mod camera;
mod diagnostics;
mod meshing;
mod scene;
mod window;

use bevy::{
    prelude::{App, AppExit, DefaultPlugins, PluginGroup},
    winit::WinitSettings,
};

fn main() -> AppExit {
    App::new()
        .insert_resource(WinitSettings::game())
        .add_plugins(DefaultPlugins.set(window::window_plugin()))
        .add_plugins((
            scene::VoxelScenePlugin,
            camera::CameraControlPlugin,
            diagnostics::DebugOverlayPlugin,
        ))
        .run()
}
