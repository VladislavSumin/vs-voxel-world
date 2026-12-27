use bevy::{
    prelude::{
        Camera, Camera3d, ClearColorConfig, Color, Commands, PerspectiveProjection, Projection,
        Transform, Vec3,
    },
    render::view::{DebandDither, Msaa, Tonemapping},
};

pub(super) fn spawn_camera(mut commands: Commands) {
    commands.spawn((
        Camera3d::default(),
        Camera {
            clear_color: ClearColorConfig::Custom(Color::srgb_u8(32, 48, 64)),
            ..Default::default()
        },
        Projection::Perspective(PerspectiveProjection {
            fov: 60_f32.to_radians(),
            ..Default::default()
        }),
        // Смотрим в центр метрового блока с координатами (0, 0, 0).
        Transform::from_xyz(3.0, 2.5, 4.0).looking_at(Vec3::splat(0.5), Vec3::Y),
        // В Bevy дизеринг выполняется при тональной компрессии, поэтому отключаем их вместе.
        Tonemapping::None,
        DebandDither::Disabled,
        Msaa::Off,
    ));
}

#[cfg(test)]
mod tests {
    use super::{Camera, Camera3d, Projection, Vec3, spawn_camera};
    use bevy::{
        asset::{AssetEvent, Assets},
        prelude::{
            App, Entity, GlobalTransform, Image, PostUpdate, Startup, TransformPlugin, Vec2,
            Window, With,
        },
        render::{camera::camera_system, texture::ManualTextureViews},
        window::{PrimaryWindow, WindowResized},
    };

    #[test]
    fn camera_frames_first_block_before_and_after_resize() {
        let mut app = App::new();
        // Запускаем штатный расчёт проекции Bevy без системного окна и видеокарты.
        app.add_plugins((crate::window_plugin(), TransformPlugin))
            .init_resource::<Assets<Image>>()
            .add_message::<AssetEvent<Image>>()
            .init_resource::<ManualTextureViews>()
            .add_systems(Startup, spawn_camera)
            .add_systems(PostUpdate, camera_system);
        app.update();
        assert_block_in_frame(&mut app, Vec2::new(1280.0, 720.0));

        let world = app.world_mut();
        let (entity, mut window) = world
            .query_filtered::<(Entity, &mut Window), With<PrimaryWindow>>()
            .single_mut(world)
            .expect("Expected exactly one primary window");
        let size = Vec2::splat(960.0);
        window.resolution.set(size.x, size.y);
        world.write_message(WindowResized {
            window: entity,
            width: size.x,
            height: size.y,
        });
        app.update();
        assert_block_in_frame(&mut app, size);
    }

    fn assert_block_in_frame(app: &mut App, size: Vec2) {
        let (camera, transform, projection) = app
            .world_mut()
            .query_filtered::<(&Camera, &GlobalTransform, &Projection), With<Camera3d>>()
            .single(app.world())
            .expect("Expected exactly one 3D camera");
        assert!(camera.is_active);
        let Projection::Perspective(perspective) = projection else {
            panic!("Expected a perspective projection");
        };
        assert!((perspective.fov.to_degrees() - 60.0).abs() < 0.001);
        assert!((perspective.aspect_ratio - size.x / size.y).abs() < 0.0001);

        let viewport = camera.logical_viewport_rect().expect("Missing viewport");
        assert_eq!(viewport.size(), size);
        let project = |point| {
            camera
                .world_to_viewport(transform, point)
                .unwrap_or_else(|error| panic!("Failed to project {point} ({error})"))
        };
        assert!(project(Vec3::splat(0.5)).abs_diff_eq(size * 0.5, 0.01));

        for x in [0.0, 1.0] {
            for y in [0.0, 1.0] {
                for z in [0.0, 1.0] {
                    let corner = Vec3::new(x, y, z);
                    assert!(
                        viewport.contains(project(corner)),
                        "Corner {corner} is outside the viewport"
                    );
                }
            }
        }
    }
}
