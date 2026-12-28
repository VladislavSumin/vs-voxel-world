use bevy::{
    asset::RenderAssetUsages,
    mesh::{Indices, PrimitiveTopology},
    prelude::{Mesh, Vec3},
};

/// Каждый индекс выбирает позицию и нормаль одной вершины.
pub(super) struct MeshData {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

/// Строит метровый куб с противоположными углами в (0, 0, 0) и (1, 1, 1).
pub(super) fn unit_cube() -> MeshData {
    // Начальный угол p и рёбра u, v. Порядок рёбер задаёт внешнюю нормаль u × v.
    const FACES: [(Vec3, Vec3, Vec3); 6] = [
        (Vec3::X, Vec3::Y, Vec3::Z),    // +X
        (Vec3::ZERO, Vec3::Z, Vec3::Y), // −X
        (Vec3::Y, Vec3::Z, Vec3::X),    // +Y
        (Vec3::ZERO, Vec3::X, Vec3::Z), // −Y
        (Vec3::Z, Vec3::X, Vec3::Y),    // +Z
        (Vec3::ZERO, Vec3::Y, Vec3::X), // −Z
    ];

    let mut data = MeshData {
        positions: Vec::with_capacity(FACES.len() * 4),
        normals: Vec::with_capacity(FACES.len() * 4),
        indices: Vec::with_capacity(FACES.len() * 6),
    };
    for (p, u, v) in FACES {
        data.push_unit_face(p, u, v);
    }
    data
}

impl MeshData {
    /// Рёбра `u` и `v` единичные и перпендикулярные, поэтому их нормаль уже единичная.
    fn push_unit_face(&mut self, p: Vec3, u: Vec3, v: Vec3) {
        let base = u32::try_from(self.positions.len()).expect("Mesh vertex index exceeds u32");
        let corners = [p, p + u, p + u + v, p + v];
        self.positions
            .extend(corners.map(|corner| corner.to_array()));
        self.normals.extend([u.cross(v).to_array(); 4]);
        self.indices.extend([0, 1, 2, 2, 3, 0].map(|i| base + i));
    }
}

impl From<MeshData> for Mesh {
    fn from(data: MeshData) -> Self {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, data.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, data.normals)
        .with_inserted_indices(Indices::U32(data.indices))
    }
}

#[cfg(test)]
mod tests {
    use super::{Indices, Mesh, PrimitiveTopology, Vec3, unit_cube};

    #[test]
    fn unit_cube_covers_all_six_faces_with_outward_triangles() {
        let mesh = Mesh::from(unit_cube());
        assert_eq!(mesh.primitive_topology(), PrimitiveTopology::TriangleList);
        let [positions, normals] = [Mesh::ATTRIBUTE_POSITION, Mesh::ATTRIBUTE_NORMAL]
            .map(|attribute| mesh.attribute(attribute).unwrap().as_float3().unwrap());
        let Some(Indices::U32(indices)) = mesh.indices() else {
            panic!("Expected u32 indices");
        };
        assert_eq!(positions.len(), 24);
        assert_eq!(normals.len(), 24);
        assert_eq!(indices.len(), 36);
        assert!(positions.iter().flatten().all(|&x| x == 0.0 || x == 1.0));

        let center = Vec3::splat(0.5);
        let (triangles, _) = indices.as_chunks::<3>();
        for normal in Vec3::AXES.into_iter().flat_map(|axis| [axis, -axis]) {
            // Выбираем треугольники по плоскости грани, независимо от их обхода и нормалей.
            let on_face = |p: Vec3| (p - center).dot(normal) == 0.5;
            let mut count = 0;
            let mut sum = Vec3::ZERO;
            for &triangle in triangles {
                let [a, b, c] = triangle.map(|i| Vec3::from(positions[i as usize]));
                if ![a, b, c].into_iter().all(on_face) {
                    continue;
                }
                assert_eq!((b - a).cross(c - a), normal);
                for i in triangle {
                    assert_eq!(normals[i as usize], normal.to_array());
                }
                count += 1;
                sum += a + b + c;
            }
            assert_eq!(count, 2, "Face {normal}");
            // Если один треугольник продублирован, общий центр сместится.
            assert_eq!(sum / 6.0, center + normal * 0.5);
        }
    }
}
