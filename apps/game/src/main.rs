mod camera;
mod scene;

use bevy::{
    prelude::{App, AppExit, DefaultPlugins, PluginGroup, Startup, Window, WindowPlugin},
    winit::WinitSettings,
};

fn main() -> AppExit {
    App::new()
        .insert_resource(WinitSettings::game())
        .add_plugins(DefaultPlugins.set(window_plugin()))
        .add_systems(
            Startup,
            (
                camera::spawn_camera,
                scene::spawn_cube,
                scene::setup_lighting,
            ),
        )
        .run()
}

fn window_plugin() -> WindowPlugin {
    WindowPlugin {
        primary_window: Some(Window {
            title: "VS Voxel World".into(),
            resolution: (1280, 720).into(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::{App, AppExit, Window, window_plugin};
    use bevy::{
        prelude::{Entity, With},
        window::{PrimaryWindow, WindowCloseRequested},
    };

    #[test]
    fn primary_window_lifecycle() {
        let mut app = App::new();
        app.add_plugins(window_plugin());
        app.update();

        let (entity, window) = app
            .world_mut()
            .query_filtered::<(Entity, &Window), With<PrimaryWindow>>()
            .single(app.world())
            .expect("Expected exactly one primary window");
        assert_eq!(window.title, "VS Voxel World");
        assert_eq!(window.resolution, (1280, 720).into());
        assert!(window.resizable);
        assert_eq!(app.should_exit(), None);

        app.world_mut()
            .write_message(WindowCloseRequested { window: entity });
        // Bevy сначала помечает окно как закрывающееся, а на следующем обновлении удаляет его.
        app.update();
        app.update();

        assert!(app.world().get::<Window>(entity).is_none());
        assert_eq!(app.should_exit(), Some(AppExit::Success));
    }
}
