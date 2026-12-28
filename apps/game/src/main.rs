mod camera;
mod diagnostics;
mod meshing;
mod scene;
mod window;

use bevy::{
    prelude::{App, AppExit, DefaultPlugins, PluginGroup, Startup},
    winit::WinitSettings,
};

fn main() -> AppExit {
    App::new()
        .insert_resource(WinitSettings::game())
        .add_plugins(DefaultPlugins.set(window::window_plugin()))
        .add_plugins((camera::CameraControlPlugin, diagnostics::DebugOverlayPlugin))
        .add_systems(Startup, (scene::spawn_demo_chunks, scene::setup_lighting))
        .run()
}
