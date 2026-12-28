use bevy::{
    asset::RenderAssetUsages,
    mesh::{Indices, PrimitiveTopology},
    prelude::{Mesh, Vec3},
};
use vs_world::{Chunk, VOXELS_PER_AXIS};

const VOXEL_SIZE: f32 = 1.0 / VOXELS_PER_AXIS as f32;

/// Каждый индекс выбирает позицию и нормаль одной вершины.
#[derive(Default)]
pub(super) struct MeshData {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

/// Строит общий меш в локальных координатах чанка. Если граней нет, возвращает `None`.
/// Пока считаем все блоки непрозрачными и сохраняем внутренние грани.
pub(super) fn opaque_chunk(chunk: &Chunk) -> Option<MeshData> {
    let mut data = MeshData::default();
    for (pos, block) in chunk.iter_blocks() {
        let origin = Vec3::new(f32::from(pos.x()), f32::from(pos.y()), f32::from(pos.z()));
        let mask = block.mask();
        if mask.is_full() {
            data.push_cube(origin, 1.0);
            continue;
        }

        for voxel in mask.iter_filled() {
            let offset = Vec3::new(
                f32::from(voxel.x()),
                f32::from(voxel.y()),
                f32::from(voxel.z()),
            ) * VOXEL_SIZE;
            data.push_cube(origin + offset, VOXEL_SIZE);
        }
    }
    (!data.indices.is_empty()).then_some(data)
}

impl MeshData {
    fn push_cube(&mut self, origin: Vec3, size: f32) {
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
            // Нормаль вычисляем по единичным рёбрам до масштабирования.
            let normal = u.cross(v);
            self.push_face(origin + p * size, u * size, v * size, normal);
        }
    }

    fn push_face(&mut self, p: Vec3, u: Vec3, v: Vec3, normal: Vec3) {
        let base = u32::try_from(self.positions.len()).expect("Mesh vertex index exceeds u32");
        let corners = [p, p + u, p + u + v, p + v];
        self.positions
            .extend(corners.map(|corner| corner.to_array()));
        self.normals.extend([normal.to_array(); 4]);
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
    use vs_world::{BlockRegistry, BlockState, BlockType, LocalBlockPos, LocalVoxelPos, VoxelMask};

    #[test]
    fn empty_chunk_has_no_mesh() {
        assert!(opaque_chunk(&Chunk::new()).is_none());
    }

    #[test]
    fn mixed_chunk_has_outward_faces_at_both_scales() {
        let registry = BlockRegistry::new(vec![BlockType { key: "vs:stone" }]).unwrap();
        let stone = registry.id("vs:stone").unwrap();
        let mut chunk = Chunk::new();
        for (x, y, z) in [(0, 0, 0), (4, 9, 15)] {
            let pos = LocalBlockPos::new(x, y, z).unwrap();
            chunk.set(pos, Some(BlockState::full(stone)));
        }

        let mut mask = VoxelMask::EMPTY;
        mask.set_filled(LocalVoxelPos::new(0, 0, 0).unwrap(), true);
        mask.set_filled(LocalVoxelPos::new(3, 1, 2).unwrap(), true);
        chunk.set(
            LocalBlockPos::new(15, 2, 7).unwrap(),
            BlockState::new(stone, mask),
        );

        let mesh = Mesh::from(opaque_chunk(&chunk).unwrap());
        assert_eq!(mesh.primitive_topology(), PrimitiveTopology::TriangleList);
        let [positions, normals] = [Mesh::ATTRIBUTE_POSITION, Mesh::ATTRIBUTE_NORMAL]
            .map(|attribute| mesh.attribute(attribute).unwrap().as_float3().unwrap());
        let Some(Indices::U32(indices)) = mesh.indices() else {
            panic!("Expected u32 indices");
        };
        let cubes = [
            (Vec3::splat(0.5), 1.0),
            (Vec3::new(15.125, 2.125, 7.125), 0.25),
            (Vec3::new(15.875, 2.375, 7.625), 0.25),
            (Vec3::new(4.5, 9.5, 15.5), 1.0),
        ];
        assert_eq!(positions.len(), cubes.len() * 24);
        assert_eq!(normals.len(), cubes.len() * 24);
        assert_eq!(indices.len(), cubes.len() * 36);

        let (triangles, _) = indices.as_chunks::<3>();
        for (center, size) in cubes {
            assert_cube(center, size, positions, normals, triangles);
        }
    }

    fn assert_cube(
        center: Vec3,
        size: f32,
        positions: &[[f32; 3]],
        normals: &[[f32; 3]],
        triangles: &[[u32; 3]],
    ) {
        let half = size * 0.5;
        for normal in Vec3::AXES.into_iter().flat_map(|axis| [axis, -axis]) {
            // Все три индекса должны указывать на углы одной грани именно этого куба.
            let on_face = |p: Vec3| {
                let offset = p - center;
                offset.abs() == Vec3::splat(half) && offset.dot(normal) == half
            };
            let mut count = 0;
            let mut sum = Vec3::ZERO;
            for &triangle in triangles {
                let [a, b, c] = triangle.map(|i| Vec3::from(positions[i as usize]));
                if ![a, b, c].into_iter().all(on_face) {
                    continue;
                }
                assert_eq!((b - a).cross(c - a), normal * (size * size));
                for i in triangle {
                    assert_eq!(normals[i as usize], normal.to_array());
                }
                count += 1;
                sum += a + b + c;
            }
            assert_eq!(count, 2, "Face {normal} of cube at {center}");
            // Если один треугольник продублирован, общий центр сместится.
            assert_eq!(sum / 6.0, center + normal * half);
        }
    }
}
