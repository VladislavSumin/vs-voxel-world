use bevy::{
    prelude::{Single, Window, WindowPlugin, With},
    window::PrimaryWindow,
};

pub(super) fn window_plugin() -> WindowPlugin {
    WindowPlugin {
        primary_window: Some(Window {
            title: "VS Voxel World".into(),
            resolution: (1280, 720).into(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

pub(super) fn primary_window_focused(window: Single<&Window, With<PrimaryWindow>>) -> bool {
    window.focused
}
