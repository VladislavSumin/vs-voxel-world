use bevy::{
    mesh::VertexAttributeValues,
    prelude::{
        Assets, Color, ColorToComponents, Commands, Cuboid, Mesh, Mesh3d, MeshMaterial3d, ResMut,
        StandardMaterial, Transform, Vec3,
    },
};

pub(super) fn spawn_cube(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.spawn((
        Mesh3d(meshes.add(cube_mesh())),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            ..Default::default()
        })),
        // Совмещаем центр Cuboid с центром ячейки (0, 0, 0).
        Transform::from_translation(Vec3::splat(0.5)),
    ));
}

fn cube_mesh() -> Mesh {
    let mut mesh = Mesh::from(Cuboid::from_length(1.0));
    let face_colors = [
        Color::srgb_u8(0x0D, 0x94, 0x88), // ±X
        Color::srgb_u8(0xA7, 0xF3, 0xD0), // ±Y
        Color::srgb_u8(0x34, 0xD3, 0x99), // ±Z
    ]
    .map(|color| color.to_linear().to_f32_array());

    // У противоположных граней нормали отличаются только знаком. По модулю выбираем ось X, Y или Z.
    let normals = mesh
        .attribute(Mesh::ATTRIBUTE_NORMAL)
        .and_then(VertexAttributeValues::as_float3)
        .expect("Expected a cuboid with 3D vertex normals");
    let colors: Vec<_> = normals
        .iter()
        .map(|&normal| face_colors[Vec3::from_array(normal).abs().max_position()])
        .collect();
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    mesh
}

#[cfg(test)]
mod tests {
    use super::{
        Assets, Color, ColorToComponents, Mesh, Mesh3d, MeshMaterial3d, StandardMaterial, Vec3,
        VertexAttributeValues, spawn_cube,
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
        assert!(material.unlit);
        assert_eq!(material.base_color, Color::WHITE);
        assert_face_colors(mesh);
    }

    fn assert_face_colors(mesh: &Mesh) {
        let normals = mesh
            .attribute(Mesh::ATTRIBUTE_NORMAL)
            .and_then(VertexAttributeValues::as_float3)
            .expect("Missing cube normals");
        let Some(VertexAttributeValues::Float32x4(colors)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            panic!("Expected RGBA vertex colors");
        };
        assert_eq!(colors.len(), normals.len());

        for (axis, color) in [
            (Vec3::X, Color::srgb_u8(13, 148, 136)),
            (Vec3::Y, Color::srgb_u8(167, 243, 208)),
            (Vec3::Z, Color::srgb_u8(52, 211, 153)),
        ] {
            for normal in [axis, -axis] {
                let face: Vec<_> = normals
                    .iter()
                    .zip(colors)
                    .filter_map(|(&n, &c)| (n == normal.to_array()).then_some(c))
                    .collect();
                assert_eq!(face, [color.to_linear().to_f32_array(); 4], "Face {normal}");
            }
        }
    }
}
