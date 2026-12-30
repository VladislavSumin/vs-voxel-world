use crate::{
    camera::{CameraControlSystems, ControlledCamera},
    scene::chunk_at,
    window::primary_window_focused,
};
use bevy::{
    diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin},
    prelude::{
        App, BackgroundColor, ButtonInput, Color, Commands, Component, DetectChanges,
        DetectChangesMut, Entity, IntoScheduleConfigs, KeyCode, Node, Plugin, PositionType,
        PostStartup, Real, Ref, Res, Single, Text, TextColor, TextFont, TextLayout, Time, Timer,
        TimerMode, Transform, UiRect, UiTargetCamera, Update, Vec3, Visibility, With, px,
    },
};
use std::time::Duration;

const FRAME_HISTORY: usize = 30;
const REFRESH_INTERVAL: Duration = Duration::from_millis(100);

pub(super) struct DebugOverlayPlugin;

impl Plugin for DebugOverlayPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FrameTimeDiagnosticsPlugin::new(FRAME_HISTORY))
            .add_systems(PostStartup, spawn_debug_overlay)
            .add_systems(
                Update,
                (
                    toggle_debug_overlay.run_if(primary_window_focused),
                    update_debug_overlay
                        .after(CameraControlSystems)
                        .after(FrameTimeDiagnosticsPlugin::diagnostic_system),
                )
                    .chain(),
            );
    }
}

#[derive(Component)]
struct DebugOverlay {
    refresh: Timer,
}

#[derive(Component)]
struct DebugOverlayText;

fn spawn_debug_overlay(mut commands: Commands, camera: Single<Entity, With<ControlledCamera>>) {
    commands
        .spawn((
            DebugOverlay {
                refresh: Timer::new(REFRESH_INTERVAL, TimerMode::Repeating),
            },
            UiTargetCamera(*camera),
            Visibility::Visible,
            Node {
                position_type: PositionType::Absolute,
                left: px(12),
                top: px(12),
                padding: UiRect::all(px(8)),
                ..Default::default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.6)),
        ))
        .with_child((
            DebugOverlayText,
            Text::default(),
            TextLayout::no_wrap(),
            TextFont::from_font_size(16.0),
            TextColor(Color::WHITE),
        ));
}

fn toggle_debug_overlay(
    keyboard: Res<ButtonInput<KeyCode>>,
    mut visibility: Single<&mut Visibility, With<DebugOverlay>>,
) {
    if keyboard.just_pressed(KeyCode::F3) {
        visibility.toggle_visible_hidden();
    }
}

fn update_debug_overlay(
    time: Res<Time<Real>>,
    diagnostics: Res<DiagnosticsStore>,
    keyboard: Res<ButtonInput<KeyCode>>,
    camera: Single<(&ControlledCamera, &Transform)>,
    overlay: Single<(&mut DebugOverlay, Ref<Visibility>)>,
    mut text: Single<&mut Text, With<DebugOverlayText>>,
) {
    let (mut overlay, visibility) = overlay.into_inner();
    if *visibility == Visibility::Hidden {
        return;
    }
    // При запуске и после F3 показываем актуальные данные сразу.
    if visibility.is_changed() {
        overlay.refresh.reset();
    } else if !overlay.refresh.tick(time.delta()).just_finished() {
        return;
    }

    let frame_ms = diagnostics
        .get(&FrameTimeDiagnosticsPlugin::FRAME_TIME)
        .and_then(|diagnostic| diagnostic.average());
    let (camera, transform) = camera.into_inner();
    let content = format_overlay(
        frame_ms,
        transform.translation,
        camera.angles_degrees(),
        camera.flight_speed(&keyboard),
    );
    text.set_if_neq(Text::new(content));
}

fn format_overlay(
    frame_ms: Option<f64>,
    position: Vec3,
    (yaw, pitch): (f32, f32),
    speed: f32,
) -> String {
    // Оба показателя рассчитываем по одному среднему интервалу между кадрами.
    let timing = match frame_ms {
        Some(ms) if ms > 0.0 => format!("FPS   {:>7.1}    {ms:>6.2} ms", 1000.0 / ms),
        _ => "FPS        --        -- ms".to_owned(),
    };
    let chunk = match chunk_at(position) {
        Some(pos) => format!("{:>7} {:>7} {:>7}", pos.x(), pos.y(), pos.z()),
        None => "     --      --      --".to_owned(),
    };
    let [x, y, z] = position.to_array();
    format!(
        "{timing}\n\
         XYZ   {x:>7.2} {y:>7.2} {z:>7.2}\n\
         Chunk {chunk}\n\
         Yaw   {yaw:>7.2}  Pitch {pitch:>7.2}\n\
         Speed {speed:>7.2} m/s"
    )
}

#[cfg(test)]
mod tests {
    use super::{
        App, ButtonInput, ControlledCamera, DebugOverlay, DebugOverlayPlugin, DebugOverlayText,
        Entity, KeyCode, Text, Time, Transform, UiTargetCamera, Vec3, Visibility, With,
    };
    use crate::{camera::CameraControlPlugin, window::window_plugin};
    use bevy::{
        diagnostic::FrameCountPlugin,
        input::{
            ButtonState, InputPlugin,
            keyboard::{Key, KeyboardInput},
            mouse::{MouseButton, MouseButtonInput, MouseMotion},
        },
        prelude::{Vec2, Virtual},
        time::{TimePlugin, TimeUpdateStrategy},
        window::PrimaryWindow,
    };
    use std::time::Duration;

    fn overlay_app(frame: Duration) -> (App, Entity, Entity) {
        let mut app = App::new();
        // Проверяем системы и содержимое текста без создания системного окна и рендерера.
        app.add_plugins((
            window_plugin(),
            FrameCountPlugin,
            TimePlugin,
            InputPlugin,
            CameraControlPlugin,
            DebugOverlayPlugin,
        ))
        .insert_resource(TimeUpdateStrategy::ManualDuration(frame));
        app.update();
        let world = app.world_mut();
        let camera = world
            .query_filtered::<Entity, With<ControlledCamera>>()
            .single(world)
            .unwrap();
        let window = world
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(world)
            .unwrap();
        (app, camera, window)
    }

    fn assert_readings(app: &mut App, label: &str, expected: &[f32]) {
        let world = app.world_mut();
        let text = world
            .query_filtered::<&Text, With<DebugOverlayText>>()
            .single(world)
            .unwrap();
        // Сравниваем показания с учётом округления на панели. Порядок строк и отступы могут меняться.
        let line = text
            .lines()
            .find(|line| line.split_whitespace().next() == Some(label))
            .unwrap_or_else(|| panic!("Missing overlay reading {label}"));
        let actual: Vec<f32> = line
            .split_whitespace()
            .filter_map(|part| part.parse().ok())
            .collect();
        assert_eq!(actual.len(), expected.len(), "{line}");
        for (value, expected) in actual.iter().zip(expected) {
            assert!(
                (value - expected).abs() < 0.01,
                "{line} (expected {expected})"
            );
        }
    }

    fn tap_key(app: &mut App, window: Entity, key_code: KeyCode, logical_key: Key) {
        for state in [ButtonState::Pressed, ButtonState::Released] {
            app.world_mut().write_message(KeyboardInput {
                window,
                key_code,
                logical_key: logical_key.clone(),
                state,
                text: None,
                repeat: false,
            });
        }
    }

    #[test]
    fn overlay_starts_on_the_controlled_camera_before_the_first_measurement() {
        let (mut app, camera, _) = overlay_app(Duration::from_millis(25));
        let world = app.world_mut();
        let (target, visibility) = world
            .query_filtered::<(&UiTargetCamera, &Visibility), With<DebugOverlay>>()
            .single(world)
            .unwrap();
        assert_eq!(target.0, camera);
        assert_eq!(*visibility, Visibility::Visible);
        assert_readings(&mut app, "FPS", &[]);
    }

    #[test]
    fn fps_and_frame_time_use_the_same_real_time_history_while_paused() {
        let (mut app, _, _) = overlay_app(Duration::from_millis(100));
        app.world_mut().resource_mut::<Time<Virtual>>().pause();
        app.update();
        assert_readings(&mut app, "FPS", &[10.0, 100.0]);
        // При истории ровно в 30 кадров интервал 100 мс уже отброшен,
        // а первый (20 мс) и последний (80 мс) ещё компенсируют друг друга.
        let mut frames = [50; 30];
        frames[0] = 20;
        frames[29] = 80;
        for ms in frames {
            let frame = Duration::from_millis(ms);
            app.insert_resource(TimeUpdateStrategy::ManualDuration(frame));
            app.update();
        }
        assert_readings(&mut app, "FPS", &[20.0, 50.0]);
    }

    #[test]
    fn overlay_reads_angles_position_and_boost_after_camera_input() {
        let (mut app, camera, window) = overlay_app(Duration::from_millis(100));
        app.world_mut().write_message(MouseButtonInput {
            window,
            button: MouseButton::Left,
            state: ButtonState::Pressed,
        });
        app.update();
        app.world_mut()
            .get_mut::<Transform>(camera)
            .unwrap()
            .translation = Vec3::new(-16.25, -0.5, 32.25);
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.press(KeyCode::ControlLeft);
        keys.press(KeyCode::Space);
        tap_key(&mut app, window, KeyCode::Equal, Key::Character("=".into()));
        app.world_mut().write_message(MouseMotion {
            delta: Vec2::new(-900.0, -3000.0),
        });
        app.update();

        let world = app.world();
        let position = world.get::<Transform>(camera).unwrap().translation;
        let control = world.get::<ControlledCamera>(camera).unwrap();
        let (yaw, _) = control.angles_degrees();
        let speed = control.flight_speed(world.resource());
        assert_readings(&mut app, "XYZ", &position.to_array());
        // За этот кадр камера поднимается через границу Y = 0.
        assert_readings(&mut app, "Chunk", &[-2.0, 0.0, 2.0]);
        assert_readings(&mut app, "Yaw", &[yaw, 90.0]);
        assert_readings(&mut app, "Speed", &[speed]);
    }

    #[test]
    fn f3_pauses_text_updates_and_resumes_immediately_without_stopping_flight() {
        let (mut app, camera, window) = overlay_app(Duration::from_millis(55));
        let position = |app: &App| app.world().get::<Transform>(camera).unwrap().translation;
        let initial = position(&app);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Space);
        tap_key(&mut app, window, KeyCode::F3, Key::F3);
        for _ in 0..5 {
            app.update();
        }
        let world = app.world_mut();
        let mut visibility = world.query_filtered::<&Visibility, With<DebugOverlay>>();
        assert_eq!(*visibility.single(world).unwrap(), Visibility::Hidden);
        assert!(position(&app).y > initial.y);
        assert_readings(&mut app, "XYZ", &initial.to_array());

        // В среднее должны войти пять кадров по 55 мс со скрытой панелью и один кадр в 25 мс.
        let frame = Duration::from_millis(25);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(frame));
        tap_key(&mut app, window, KeyCode::F3, Key::F3);
        app.update();
        assert_eq!(
            *visibility.single(app.world()).unwrap(),
            Visibility::Visible
        );
        let resumed = position(&app);
        assert_readings(&mut app, "FPS", &[20.0, 50.0]);
        assert_readings(&mut app, "XYZ", &resumed.to_array());
        for _ in 0..3 {
            app.update();
        }
        assert_readings(&mut app, "XYZ", &resumed.to_array());
        app.update();
        let refreshed = position(&app);
        assert!(refreshed.y > resumed.y);
        assert_readings(&mut app, "XYZ", &refreshed.to_array());
    }
}
