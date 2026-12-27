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
    use super::{
        Assets, Color, DirectionalLight, GlobalAmbientLight, Mesh, Mesh3d, MeshMaterial3d,
        StandardMaterial, Transform, Vec3, setup_lighting, spawn_cube,
    };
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

        let (mesh, material, transform) = app
            .world_mut()
            .query::<(&Mesh3d, &MeshMaterial3d<StandardMaterial>, &GlobalTransform)>()
            .single(app.world())
            .expect("Expected exactly one cube");
        let mesh = app
            .world()
            .resource::<Assets<Mesh>>()
            .get(mesh)
            .expect("Missing cube mesh");
        let material = app
            .world()
            .resource::<Assets<StandardMaterial>>()
            .get(material)
            .expect("Missing cube material");

        assert_eq!(
            *transform,
            GlobalTransform::from_translation(Vec3::splat(0.5))
        );
        let bounds = mesh.get_aabb().expect("Missing cube bounds");
        assert_eq!(transform.transform_point(bounds.min().into()), Vec3::ZERO);
        assert_eq!(transform.transform_point(bounds.max().into()), Vec3::ONE);
        assert!(mesh.contains_attribute(Mesh::ATTRIBUTE_NORMAL));
        assert!(!mesh.contains_attribute(Mesh::ATTRIBUTE_COLOR));
        assert!(!material.unlit);
        assert_eq!(material.base_color, Color::srgb_u8(52, 211, 153));
        assert_eq!(material.perceptual_roughness, 0.8);
    }

    #[test]
    fn scene_uses_directional_and_ambient_light_without_shadows() {
        let mut app = App::new();
        app.add_systems(Startup, setup_lighting);
        app.update();

        let (light, transform) = app
            .world_mut()
            .query::<(&DirectionalLight, &Transform)>()
            .single(app.world())
            .expect("Expected exactly one directional light");
        let direction = Vec3::new(-1.0, -3.0, -2.0).normalize();
        assert!(transform.forward().abs_diff_eq(direction, 1e-6));
        assert_eq!(light.color, Color::WHITE);
        assert_eq!(light.illuminance, 3_500.0);
        assert!(!light.shadow_maps_enabled);
        assert!(!light.contact_shadows_enabled);

        let ambient = app.world().resource::<GlobalAmbientLight>();
        assert_eq!(ambient.color, Color::WHITE);
        assert_eq!(ambient.brightness, 400.0);
    }
}
