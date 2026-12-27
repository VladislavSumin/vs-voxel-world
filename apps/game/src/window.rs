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

#[cfg(test)]
mod tests {
    use super::{PrimaryWindow, Window, With, window_plugin};
    use bevy::{
        prelude::{App, AppExit, Entity},
        window::WindowCloseRequested,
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
