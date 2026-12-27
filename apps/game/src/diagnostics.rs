use crate::{
    camera::{CameraControlSystems, ControlledCamera},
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
    let [x, y, z] = position.to_array();
    format!(
        "{timing}\n\
         XYZ   {x:>7.2} {y:>7.2} {z:>7.2}\n\
         Yaw   {yaw:>7.2}  Pitch {pitch:>7.2}\n\
         Speed {speed:>7.2} m/s"
    )
}

#[cfg(test)]
mod tests {
    use super::{
        App, ButtonInput, ControlledCamera, DebugOverlay, DebugOverlayPlugin, DebugOverlayText,
        Entity, KeyCode, Node, Text, Time, Transform, UiTargetCamera, Vec3, Visibility, With, px,
    };
    use crate::{camera::CameraControlPlugin, window::window_plugin};
    use bevy::{
        diagnostic::{DiagnosticsStore, FrameCountPlugin, FrameTimeDiagnosticsPlugin},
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

    fn line(app: &mut App, index: usize) -> String {
        let world = app.world_mut();
        let text = world
            .query_filtered::<&Text, With<DebugOverlayText>>()
            .single(world)
            .unwrap();
        // Ширина колонок не влияет на показания.
        text.lines()
            .nth(index)
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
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
        let (node, target, visibility) = world
            .query_filtered::<(&Node, &UiTargetCamera, &Visibility), With<DebugOverlay>>()
            .single(world)
            .unwrap();
        assert_eq!(target.0, camera);
        assert_eq!(*visibility, Visibility::Visible);
        assert_eq!((node.left, node.top), (px(12), px(12)));
        assert_eq!(line(&mut app, 0), "FPS -- -- ms");
        assert_eq!(line(&mut app, 1), "XYZ 3.00 2.50 4.00");
        assert_eq!(line(&mut app, 2), "Yaw 35.54 Pitch -24.94");
        assert_eq!(line(&mut app, 3), "Speed 2.00 m/s");
    }

    #[test]
    fn frame_timing_uses_real_time_even_when_the_game_is_paused() {
        for (fps, expected) in [
            (30, "FPS 30.0 33.33 ms"),
            (60, "FPS 60.0 16.67 ms"),
            (120, "FPS 120.0 8.33 ms"),
        ] {
            let (mut app, _, _) = overlay_app(Duration::from_secs(1) / fps);
            app.world_mut().resource_mut::<Time<Virtual>>().pause();
            for _ in 0..fps / 5 {
                app.update();
            }
            assert_eq!(line(&mut app, 0), expected);
        }
    }

    #[test]
    fn fps_and_frame_time_use_the_same_last_thirty_intervals() {
        let (mut app, _, _) = overlay_app(Duration::from_millis(100));
        app.update();
        assert_eq!(line(&mut app, 0), "FPS 10.0 100.00 ms");
        // Через 30 кадров первое измерение должно уйти из истории.
        for _ in 0..15 {
            for ms in [20, 80] {
                let frame = Duration::from_millis(ms);
                app.insert_resource(TimeUpdateStrategy::ManualDuration(frame));
                app.update();
            }
        }
        assert_eq!(line(&mut app, 0), "FPS 20.0 50.00 ms");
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
            .translation = Vec3::new(-1.25, -2.0, -3.25);
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.press(KeyCode::ControlLeft);
        keys.press(KeyCode::Space);
        tap_key(&mut app, window, KeyCode::Equal, Key::Character("=".into()));
        app.world_mut().write_message(MouseMotion {
            delta: Vec2::new(-900.0, -3000.0),
        });
        app.update();
        assert_eq!(line(&mut app, 1), "XYZ -1.25 -1.05 -3.25");
        assert_eq!(line(&mut app, 2), "Yaw 125.54 Pitch 90.00");
        assert_eq!(line(&mut app, 3), "Speed 9.51 m/s");

        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release_all();
        app.world_mut().write_message(MouseMotion {
            delta: Vec2::new(0.0, 3000.0),
        });
        app.update();
        assert_eq!(line(&mut app, 2), "Yaw 125.54 Pitch -90.00");
        assert_eq!(line(&mut app, 3), "Speed 2.38 m/s");
    }

    #[test]
    fn f3_pauses_text_updates_and_resumes_immediately_without_stopping_flight() {
        let (mut app, camera, window) = overlay_app(Duration::from_millis(25));
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Space);
        tap_key(&mut app, window, KeyCode::F3, Key::F3);
        for _ in 0..6 {
            app.update();
        }
        let world = app.world_mut();
        let mut visibility = world.query_filtered::<&Visibility, With<DebugOverlay>>();
        assert_eq!(*visibility.single(world).unwrap(), Visibility::Hidden);
        let timing = world
            .resource::<DiagnosticsStore>()
            .get(&FrameTimeDiagnosticsPlugin::FRAME_TIME)
            .unwrap();
        assert_eq!(timing.history_len(), 6);
        let height = app.world().get::<Transform>(camera).unwrap().translation.y;
        assert!((height - 2.8).abs() < 1e-5);
        assert_eq!(line(&mut app, 1), "XYZ 3.00 2.50 4.00");

        tap_key(&mut app, window, KeyCode::F3, Key::F3);
        app.update();
        assert_eq!(
            *visibility.single(app.world()).unwrap(),
            Visibility::Visible
        );
        assert_eq!(line(&mut app, 0), "FPS 40.0 25.00 ms");
        assert_eq!(line(&mut app, 1), "XYZ 3.00 2.85 4.00");
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(line(&mut app, 1), "XYZ 3.00 2.85 4.00");
        app.update();
        assert_eq!(line(&mut app, 1), "XYZ 3.00 3.05 4.00");
    }
}
