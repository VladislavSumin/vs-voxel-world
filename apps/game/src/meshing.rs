use bevy::{
    asset::RenderAssetUsages,
    mesh::{Indices, PrimitiveTopology},
    prelude::{Mesh, Vec3},
};
use vs_world::Chunk;

/// Каждый индекс выбирает позицию и нормаль одной вершины.
#[derive(Default)]
pub(super) struct MeshData {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

/// Строит общий меш в локальных координатах чанка. Если граней нет, возвращает `None`.
/// Пока считаем все полные блоки непрозрачными, а частичные пропускаем.
pub(super) fn opaque_chunk(chunk: &Chunk) -> Option<MeshData> {
    let mut data = MeshData::default();
    for (pos, block) in chunk.iter_blocks() {
        if block.mask().is_full() {
            let origin = Vec3::new(f32::from(pos.x()), f32::from(pos.y()), f32::from(pos.z()));
            data.push_unit_cube(origin);
        }
    }
    (!data.indices.is_empty()).then_some(data)
}

impl MeshData {
    fn push_unit_cube(&mut self, origin: Vec3) {
        // Начальный угол p и рёбра u, v. Порядок рёбер задаёт внешнюю нормаль u × v.
        const FACES: [(Vec3, Vec3, Vec3); 6] = [
            (Vec3::X, Vec3::Y, Vec3::Z),    // +X
            (Vec3::ZERO, Vec3::Z, Vec3::Y), // −X
            (Vec3::Y, Vec3::Z, Vec3::X),    // +Y
            (Vec3::ZERO, Vec3::X, Vec3::Z), // −Y
            (Vec3::Z, Vec3::X, Vec3::Y),    // +Z
            (Vec3::ZERO, Vec3::Y, Vec3::X), // −Z
        ];
        for (p, u, v) in FACES {
            self.push_unit_face(origin + p, u, v);
        }
    }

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
    use super::{Chunk, Indices, Mesh, PrimitiveTopology, Vec3, opaque_chunk};
    use vs_world::{BlockRegistry, BlockState, BlockType, LocalBlockPos};

    #[test]
    fn empty_chunk_has_no_mesh() {
        assert!(opaque_chunk(&Chunk::new()).is_none());
    }

    #[test]
    fn chunk_mesh_covers_each_block_with_outward_triangles() {
        let registry = BlockRegistry::new(vec![BlockType { key: "vs:stone" }]).unwrap();
        let stone = BlockState::full(registry.id("vs:stone").unwrap());
        let mut chunk = Chunk::new();
        for (x, y, z) in [(0, 0, 0), (15, 2, 7)] {
            chunk.set(LocalBlockPos::new(x, y, z).unwrap(), Some(stone));
        }

        let mesh = Mesh::from(opaque_chunk(&chunk).unwrap());
        assert_eq!(mesh.primitive_topology(), PrimitiveTopology::TriangleList);
        let [positions, normals] = [Mesh::ATTRIBUTE_POSITION, Mesh::ATTRIBUTE_NORMAL]
            .map(|attribute| mesh.attribute(attribute).unwrap().as_float3().unwrap());
        let Some(Indices::U32(indices)) = mesh.indices() else {
            panic!("Expected u32 indices");
        };
        assert_eq!(positions.len(), 2 * 24);
        assert_eq!(normals.len(), 2 * 24);
        assert_eq!(indices.len(), 2 * 36);

        let (triangles, _) = indices.as_chunks::<3>();
        for center in [Vec3::splat(0.5), Vec3::new(15.5, 2.5, 7.5)] {
            assert_unit_cube(center, positions, normals, triangles);
        }
    }

    fn assert_unit_cube(
        center: Vec3,
        positions: &[[f32; 3]],
        normals: &[[f32; 3]],
        triangles: &[[u32; 3]],
    ) {
        for normal in Vec3::AXES.into_iter().flat_map(|axis| [axis, -axis]) {
            // Все три индекса должны указывать на углы одной грани именно этого блока.
            let on_face = |p: Vec3| {
                let offset = p - center;
                offset.abs() == Vec3::splat(0.5) && offset.dot(normal) == 0.5
            };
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
            assert_eq!(count, 2, "Face {normal} of cube at {center}");
            // Если один треугольник продублирован, общий центр сместится.
            assert_eq!(sum / 6.0, center + normal * 0.5);
        }
    }
}
