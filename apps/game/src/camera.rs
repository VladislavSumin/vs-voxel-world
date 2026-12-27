use bevy::{
    prelude::{
        App, ButtonInput, Camera, Camera3d, ClearColorConfig, Color, Commands, Component, KeyCode,
        PerspectiveProjection, Plugin, Projection, Res, Single, Startup, Time, Transform, Update,
        Vec3, With,
    },
    render::view::{DebandDither, Msaa, Tonemapping},
};

const CAMERA_SPEED: f32 = 2.0; // м/с

pub(super) struct CameraControlPlugin;

impl Plugin for CameraControlPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_camera)
            .add_systems(Update, move_camera);
    }
}

#[derive(Component)]
struct ControlledCamera;

fn spawn_camera(mut commands: Commands) {
    commands.spawn((
        ControlledCamera,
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

fn move_camera(
    keyboard: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut camera: Single<&mut Transform, With<ControlledCamera>>,
) {
    let axis = |positive, negative| {
        f32::from(keyboard.pressed(positive)) - f32::from(keyboard.pressed(negative))
    };

    // Без крена ось вправо сохраняет курс даже при взгляде строго вверх или вниз.
    let right = camera.right().as_vec3().with_y(0.0).normalize_or_zero();
    let forward = Vec3::Y.cross(right);
    let direction = forward * axis(KeyCode::KeyW, KeyCode::KeyS)
        + right * axis(KeyCode::KeyD, KeyCode::KeyA)
        + Vec3::Y * axis(KeyCode::Space, KeyCode::ShiftLeft);

    // Ограничиваем общую скорость, в том числе при движении по диагонали с набором высоты.
    if let Some(direction) = direction.try_normalize() {
        camera.translation += direction * CAMERA_SPEED * time.delta_secs();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ButtonInput, Camera, Camera3d, CameraControlPlugin, ControlledCamera, KeyCode, Projection,
        Transform, Vec3, spawn_camera,
    };
    use bevy::{
        asset::{AssetEvent, Assets},
        input::InputPlugin,
        prelude::{
            App, Entity, GlobalTransform, Image, PostUpdate, Quat, Startup, TransformPlugin, Vec2,
            Window, With,
        },
        render::{camera::camera_system, texture::ManualTextureViews},
        time::{TimePlugin, TimeUpdateStrategy},
        window::{PrimaryWindow, WindowResized},
    };
    use std::{f32::consts::FRAC_PI_2, time::Duration};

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

    fn movement_app(fps: u32) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((TimePlugin, InputPlugin, CameraControlPlugin))
            .insert_resource(TimeUpdateStrategy::ManualDuration(
                Duration::from_secs(1) / fps,
            ));
        // В первом кадре Bevy создаёт камеру и запускает часы с нулевым шагом.
        app.update();
        let camera = app
            .world_mut()
            .query_filtered::<Entity, With<ControlledCamera>>()
            .single(app.world())
            .expect("Expected exactly one controlled camera");
        (app, camera)
    }

    fn hold_keys(app: &mut App, keys: &[KeyCode]) {
        let mut keyboard = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keyboard.release_all();
        for &key in keys {
            keyboard.press(key);
        }
    }

    fn position(app: &App, camera: Entity) -> Vec3 {
        app.world().get::<Transform>(camera).unwrap().translation
    }

    #[test]
    fn movement_follows_horizontal_heading_and_world_up() {
        use KeyCode::{KeyA, KeyD, KeyS, KeyW, ShiftLeft, Space};

        let (mut app, camera) = movement_app(10);
        // Из начальной позиции к центру куба по плоскости XZ.
        let forward = Vec3::new(-2.5, 0.0, -3.5).normalize();
        let right = Vec3::new(3.5, 0.0, -2.5).normalize();
        for (keys, direction) in [
            (&[KeyW][..], forward),
            (&[KeyS], -forward),
            (&[KeyA], -right),
            (&[KeyD], right),
            (&[Space], Vec3::Y),
            (&[ShiftLeft], Vec3::NEG_Y),
            (&[KeyW, KeyD], forward + right),
            (&[KeyW, Space], forward + Vec3::Y),
            (&[KeyA, KeyS, ShiftLeft], -right - forward - Vec3::Y),
            (&[KeyW, KeyS], Vec3::ZERO),
            (&[KeyA, KeyD], Vec3::ZERO),
            (&[Space, ShiftLeft], Vec3::ZERO),
            (&[KeyW, KeyS, Space], Vec3::Y),
            (&[], Vec3::ZERO),
        ] {
            let start = position(&app, camera);
            hold_keys(&mut app, keys);
            app.update();
            let movement = position(&app, camera) - start;
            let expected = direction.normalize_or_zero() * 0.2;
            assert!(
                movement.abs_diff_eq(expected, 1e-6),
                "{keys:?}: {movement:?}"
            );
        }
    }

    #[test]
    fn horizontal_movement_depends_on_yaw_but_not_pitch() {
        let (mut app, camera) = movement_app(10);
        hold_keys(&mut app, &[KeyCode::KeyW]);
        for pitch in [-FRAC_PI_2, 0.0, FRAC_PI_2] {
            let rotation = Quat::from_rotation_y(FRAC_PI_2) * Quat::from_rotation_x(pitch);
            app.world_mut()
                .get_mut::<Transform>(camera)
                .unwrap()
                .rotation = rotation;
            let start = position(&app, camera);
            app.update();
            let movement = position(&app, camera) - start;
            assert!(movement.abs_diff_eq(Vec3::NEG_X * 0.2, 1e-6));
        }
    }

    #[test]
    fn diagonal_flight_covers_two_meters_per_second_at_different_frame_rates() {
        for fps in [30, 120] {
            let (mut app, camera) = movement_app(fps);
            let start = position(&app, camera);
            hold_keys(&mut app, &[KeyCode::KeyW, KeyCode::KeyD, KeyCode::Space]);
            for _ in 0..fps {
                app.update();
            }
            let distance = position(&app, camera).distance(start);
            assert!((distance - 2.0).abs() < 1e-4, "{fps} FPS: {distance} m");
        }
    }

    #[test]
    fn only_the_controlled_camera_moves_while_a_key_is_held() {
        let (mut app, camera) = movement_app(60);
        let other = app.world_mut().spawn(Camera3d::default()).id();
        let start = position(&app, camera);
        hold_keys(&mut app, &[KeyCode::Space]);
        app.update();
        let end = position(&app, camera);
        assert!(end.y > start.y);
        assert_eq!(position(&app, other), Vec3::ZERO);

        hold_keys(&mut app, &[]);
        app.update();
        assert_eq!(position(&app, camera), end);
    }
}
