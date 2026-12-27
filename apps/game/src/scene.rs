use bevy::prelude::{
    Assets, Color, Commands, Cuboid, DirectionalLight, GlobalAmbientLight, Mesh, Mesh3d,
    MeshMaterial3d, ResMut, StandardMaterial, Transform, Vec3,
};

pub(super) fn spawn_cube(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::from_length(1.0))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb_u8(0x34, 0xD3, 0x99),
            perceptual_roughness: 0.8,
            ..Default::default()
        })),
        // Совмещаем центр Cuboid с центром ячейки (0, 0, 0).
        Transform::from_translation(Vec3::splat(0.5)),
    ));
}

pub(super) fn setup_lighting(mut commands: Commands) {
    commands.spawn((
        DirectionalLight {
            illuminance: 3_500.0,
            ..Default::default()
        },
        // Свет падает под разными углами на верхнюю и две боковые грани куба.
        Transform::IDENTITY.looking_to(Vec3::new(-1.0, -3.0, -2.0), Vec3::Y),
    ));
    commands.insert_resource(GlobalAmbientLight {
        brightness: 400.0,
        ..Default::default()
    });
}

#[cfg(test)]
mod tests {
    use super::{Assets, Mesh, Mesh3d, StandardMaterial, Vec3, spawn_cube};
    use bevy::{
        camera::primitives::MeshAabb,
        prelude::{App, GlobalTransform, Startup, TransformPlugin},
    };

    #[test]
    fn first_cube_occupies_the_origin_block() {
        let mut app = App::new();
        app.add_plugins(TransformPlugin)
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_systems(Startup, spawn_cube);
        app.update();

        let (mesh, transform) = app
            .world_mut()
            .query::<(&Mesh3d, &GlobalTransform)>()
            .single(app.world())
            .expect("Expected exactly one cube");
        let mesh = app
            .world()
            .resource::<Assets<Mesh>>()
            .get(mesh)
            .expect("Missing cube mesh");
        let bounds = mesh
            .clone()
            .transformed_by(transform.compute_transform())
            .get_aabb()
            .expect("Missing cube bounds");
        assert_eq!(Vec3::from(bounds.min()), Vec3::ZERO);
        assert_eq!(Vec3::from(bounds.max()), Vec3::ONE);
    }
}
