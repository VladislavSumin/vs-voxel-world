use bevy::{
    input::mouse::{AccumulatedMouseMotion, MouseButtonInput},
    prelude::{
        App, ButtonInput, Camera, Camera3d, ClearColorConfig, Color, Commands, Component,
        DetectChanges, Entity, EulerRot, IntoScheduleConfigs, KeyCode, MessageReader, MouseButton,
        PerspectiveProjection, Plugin, Projection, Quat, Ref, Res, Single, Startup, Time,
        Transform, Update, Vec2, Vec3, Window, With,
    },
    render::view::{DebandDither, Msaa, Tonemapping},
    window::{CursorGrabMode, CursorOptions, PrimaryWindow},
};
use std::f32::consts::{FRAC_PI_2, TAU};

const CAMERA_SPEED: f32 = 2.0; // м/с
const MOUSE_SENSITIVITY: f32 = 0.1_f32.to_radians();

pub(super) struct CameraControlPlugin;

impl Plugin for CameraControlPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_camera).add_systems(
            Update,
            (
                update_cursor_capture,
                rotate_camera,
                move_camera.run_if(primary_window_focused),
            )
                .chain(),
        );
    }
}

// При взгляде строго вверх или вниз (pitch = ±90°) оси курса и крена лежат
// на одной прямой. При разложении кватерниона на углы Эйлера их повороты
// нельзя однозначно разделить. Храним yaw и pitch отдельно, чтобы не терять
// курс для WASD, и строим из них поворот без крена.
#[derive(Component)]
struct ControlledCamera {
    yaw: f32,
    pitch: f32,
}

fn spawn_camera(mut commands: Commands) {
    // Смотрим в центр метрового блока с координатами (0, 0, 0).
    let transform = Transform::from_xyz(3.0, 2.5, 4.0).looking_at(Vec3::splat(0.5), Vec3::Y);
    let (yaw, pitch, _) = transform.rotation.to_euler(EulerRot::YXZ);
    commands.spawn((
        ControlledCamera { yaw, pitch },
        Camera3d::default(),
        Camera {
            clear_color: ClearColorConfig::Custom(Color::srgb_u8(32, 48, 64)),
            ..Default::default()
        },
        Projection::Perspective(PerspectiveProjection {
            fov: 60_f32.to_radians(),
            ..Default::default()
        }),
        transform,
        // В Bevy дизеринг выполняется при тональной компрессии, поэтому отключаем их вместе.
        Tonemapping::None,
        DebandDither::Disabled,
        Msaa::Off,
    ));
}

fn primary_window_focused(window: Single<&Window, With<PrimaryWindow>>) -> bool {
    window.focused
}

fn update_cursor_capture(
    primary: Single<(Entity, &Window, &mut CursorOptions), With<PrimaryWindow>>,
    mut clicks: MessageReader<MouseButtonInput>,
    keyboard: Res<ButtonInput<KeyCode>>,
) {
    let (entity, window, mut cursor) = primary.into_inner();
    let mut grab_mode = cursor.grab_mode;
    for click in clicks.read() {
        if click.window == entity && click.button == MouseButton::Left && click.state.is_pressed() {
            grab_mode = CursorGrabMode::Locked;
        }
    }
    if !window.focused || keyboard.just_pressed(KeyCode::Escape) {
        grab_mode = CursorGrabMode::None;
    }

    // При отказе в захвате Bevy откатывает grab_mode, но оставляет курсор скрытым.
    let visible = grab_mode == CursorGrabMode::None;
    if cursor.grab_mode != grab_mode || cursor.visible != visible {
        cursor.grab_mode = grab_mode;
        cursor.visible = visible;
    }
}

fn rotate_camera(
    motion: Res<AccumulatedMouseMotion>,
    cursor: Single<Ref<CursorOptions>, With<PrimaryWindow>>,
    camera: Single<(&mut ControlledCamera, &mut Transform)>,
) {
    // В кадре захвата смещение включает движения мыши до щелчка.
    if cursor.grab_mode == CursorGrabMode::None || cursor.is_changed() || motion.delta == Vec2::ZERO
    {
        return;
    }

    let (mut camera, mut transform) = camera.into_inner();
    // Bevy уже суммировал смещение мыши за кадр, поэтому время кадра здесь не нужно.
    let delta = motion.delta * MOUSE_SENSITIVITY;
    camera.yaw = (camera.yaw - delta.x).rem_euclid(TAU);
    camera.pitch = (camera.pitch - delta.y).clamp(-FRAC_PI_2, FRAC_PI_2);
    transform.rotation = Quat::from_euler(EulerRot::YXZ, camera.yaw, camera.pitch, 0.0);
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
        ButtonInput, Camera, Camera3d, CameraControlPlugin, ControlledCamera, CursorGrabMode,
        CursorOptions, KeyCode, MouseButton, MouseButtonInput, Projection, Transform, Vec3,
        spawn_camera,
    };
    use bevy::{
        asset::{AssetEvent, Assets},
        input::{
            ButtonState, InputPlugin,
            keyboard::{Key, KeyboardInput},
            mouse::MouseMotion,
        },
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

    fn camera_app(fps: u32) -> (App, Entity, Entity) {
        let mut app = App::new();
        app.add_plugins((
            crate::window_plugin(),
            TimePlugin,
            InputPlugin,
            CameraControlPlugin,
        ))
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
        let window = app
            .world_mut()
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(app.world())
            .expect("Expected exactly one primary window");
        (app, camera, window)
    }

    fn hold_keys(app: &mut App, keys: &[KeyCode]) {
        let mut keyboard = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keyboard.release_all();
        for &key in keys {
            keyboard.press(key);
        }
    }

    fn position(app: &App, camera: Entity) -> Vec3 {
        transform(app, camera).translation
    }

    fn transform(app: &App, camera: Entity) -> Transform {
        *app.world().get::<Transform>(camera).unwrap()
    }

    #[test]
    fn movement_follows_horizontal_heading_and_world_up() {
        use KeyCode::{KeyA, KeyD, KeyS, KeyW, ShiftLeft, Space};

        let (mut app, camera, _) = camera_app(10);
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
        let (mut app, camera, _) = camera_app(10);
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
            let (mut app, camera, _) = camera_app(fps);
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
        let (mut app, camera, _) = camera_app(60);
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

    fn click(app: &mut App, window: Entity) {
        for state in [ButtonState::Pressed, ButtonState::Released] {
            app.world_mut().write_message(MouseButtonInput {
                button: MouseButton::Left,
                state,
                window,
            });
        }
    }

    fn mouse_frame(app: &mut App, x: f32, y: f32) {
        app.world_mut().write_message(MouseMotion {
            delta: Vec2::new(x, y),
        });
        app.update();
    }

    fn assert_cursor(app: &App, window: Entity, mode: CursorGrabMode) {
        let cursor = app.world().get::<CursorOptions>(window).unwrap();
        assert_eq!(cursor.grab_mode, mode);
        assert_eq!(cursor.visible, mode == CursorGrabMode::None);
    }

    #[test]
    fn cursor_capture_and_release_preserve_the_initial_view() {
        let (mut app, camera, window) = camera_app(60);
        let initial = transform(&app, camera);
        assert_cursor(&app, window, CursorGrabMode::None);

        let other = app.world_mut().spawn(Window::default()).id();
        click(&mut app, other);
        mouse_frame(&mut app, 15.0, -20.0);
        assert_cursor(&app, window, CursorGrabMode::None);
        assert_eq!(transform(&app, camera), initial);

        click(&mut app, window);
        mouse_frame(&mut app, 100.0, 100.0);
        assert_cursor(&app, window, CursorGrabMode::Locked);
        app.update();
        assert_eq!(transform(&app, camera), initial);

        app.world_mut().write_message(KeyboardInput {
            key_code: KeyCode::Escape,
            logical_key: Key::Escape,
            state: ButtonState::Pressed,
            text: None,
            repeat: false,
            window,
        });
        mouse_frame(&mut app, 10.0, 50.0);
        assert_cursor(&app, window, CursorGrabMode::None);
        assert_eq!(transform(&app, camera), initial);
    }

    #[test]
    fn losing_focus_releases_the_cursor_and_stops_the_camera() {
        let (mut app, camera, window) = camera_app(60);
        click(&mut app, window);
        app.update();
        let initial = transform(&app, camera);
        app.world_mut().get_mut::<Window>(window).unwrap().focused = false;
        hold_keys(&mut app, &[KeyCode::KeyW]);
        mouse_frame(&mut app, 50.0, -10.0);
        assert_cursor(&app, window, CursorGrabMode::None);
        assert_eq!(transform(&app, camera), initial);

        hold_keys(&mut app, &[]);
        app.world_mut().get_mut::<Window>(window).unwrap().focused = true;
        mouse_frame(&mut app, 50.0, -10.0);
        assert_cursor(&app, window, CursorGrabMode::None);
        assert_eq!(transform(&app, camera), initial);

        click(&mut app, window);
        mouse_frame(&mut app, 50.0, -10.0);
        assert_cursor(&app, window, CursorGrabMode::Locked);
        assert_eq!(transform(&app, camera), initial);
        mouse_frame(&mut app, 50.0, -10.0);
        assert_ne!(transform(&app, camera).rotation, initial.rotation);
    }

    #[test]
    fn failed_grab_restores_cursor_visibility() {
        let (mut app, _, window) = camera_app(60);
        click(&mut app, window);
        app.update();
        // Имитируем откат режима захвата в оконном модуле Bevy.
        app.world_mut()
            .get_mut::<CursorOptions>(window)
            .unwrap()
            .grab_mode = CursorGrabMode::None;
        app.update();
        assert_cursor(&app, window, CursorGrabMode::None);
    }

    #[test]
    fn mouse_turn_applies_before_keyboard_movement() {
        let (mut app, camera, window) = camera_app(10);
        let other = app.world_mut().spawn(Camera3d::default()).id();
        let start = transform(&app, camera);
        click(&mut app, window);
        app.update();
        hold_keys(&mut app, &[KeyCode::KeyW]);
        // Два события за кадр дают поворот вправо на 90° и вверх на 10°.
        app.world_mut().write_message(MouseMotion {
            delta: Vec2::new(300.0, -40.0),
        });
        mouse_frame(&mut app, 600.0, -60.0);
        let end = transform(&app, camera);
        let expected_pitch = start.forward().y.asin() + 10_f32.to_radians();
        assert!((end.forward().y - expected_pitch.sin()).abs() < 1e-6);
        assert!((end.translation - start.translation).abs_diff_eq(start.right() * 0.2, 1e-6));
        assert_eq!(transform(&app, other), Transform::IDENTITY);
    }

    #[test]
    fn vertical_look_preserves_heading_at_both_pitch_limits() {
        let (mut app, camera, window) = camera_app(10);
        click(&mut app, window);
        app.update();
        for sign in [1.0, -1.0] {
            let start = transform(&app, camera);
            // При вертикальном взгляде поворачиваемся вправо и летим по новому курсу.
            mouse_frame(&mut app, 0.0, -3000.0 * sign);
            hold_keys(&mut app, &[KeyCode::KeyW]);
            mouse_frame(&mut app, 900.0, 0.0);
            let vertical = transform(&app, camera);
            assert!(vertical.forward().abs_diff_eq(Vec3::Y * sign, 1e-6));
            let movement = vertical.translation - start.translation;
            assert!(movement.abs_diff_eq(start.right() * 0.2, 1e-6));

            hold_keys(&mut app, &[]);
            mouse_frame(&mut app, 0.0, 900.0 * sign);
            let horizontal = transform(&app, camera);
            assert!(
                horizontal
                    .forward()
                    .abs_diff_eq(start.right().as_vec3(), 1e-6)
            );
            assert!(horizontal.up().abs_diff_eq(Vec3::Y, 1e-6));
        }
    }

    #[test]
    fn mouse_look_is_independent_of_frame_rate_and_has_no_roll() {
        let view = |fps| {
            let (mut app, camera, window) = camera_app(fps);
            click(&mut app, window);
            app.update();
            for _ in 0..fps {
                mouse_frame(&mut app, -4200.0 / fps as f32, 300.0 / fps as f32);
                assert!(transform(&app, camera).right().y.abs() < 1e-6);
            }
            transform(&app, camera).rotation
        };
        assert!(view(30).abs_diff_eq(view(120), 1e-5));
    }
}
