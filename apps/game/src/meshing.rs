use bevy::{
    asset::RenderAssetUsages,
    mesh::{Indices, PrimitiveTopology},
    prelude::{Mesh, Vec3},
};
use vs_world::{Chunk, LocalBlockPos, LocalVoxelPos, VOXELS_PER_AXIS};

const VOXEL_SIZE: f32 = 1.0 / VOXELS_PER_AXIS as f32;

/// Грань единичного куба. Шаг к соседу направлен вдоль внешней нормали `u × v`.
struct Face {
    p: Vec3,
    u: Vec3,
    v: Vec3,
    step: [i8; 3],
}

impl Face {
    const fn new(p: Vec3, u: Vec3, v: Vec3, step: [i8; 3]) -> Self {
        Self { p, u, v, step }
    }

    /// Смещает координаты на шаг к соседу. Границы сетки проверяет конструктор позиции.
    fn step_from(&self, x: u8, y: u8, z: u8) -> Option<[u8; 3]> {
        let [dx, dy, dz] = self.step;
        Some([
            x.checked_add_signed(dx)?,
            y.checked_add_signed(dy)?,
            z.checked_add_signed(dz)?,
        ])
    }

    /// Возвращает `None`, если соседний воксель лежит за пределами блока.
    fn neighbor_voxel(&self, pos: LocalVoxelPos) -> Option<LocalVoxelPos> {
        let [x, y, z] = self.step_from(pos.x(), pos.y(), pos.z())?;
        LocalVoxelPos::new(x, y, z)
    }

    /// Возвращает `None`, если соседний блок лежит за пределами чанка.
    fn neighbor_block(&self, pos: LocalBlockPos) -> Option<LocalBlockPos> {
        let [x, y, z] = self.step_from(pos.x(), pos.y(), pos.z())?;
        LocalBlockPos::new(x, y, z)
    }
}

const FACES: [Face; 6] = [
    Face::new(Vec3::X, Vec3::Y, Vec3::Z, [1, 0, 0]),
    Face::new(Vec3::ZERO, Vec3::Z, Vec3::Y, [-1, 0, 0]),
    Face::new(Vec3::Y, Vec3::Z, Vec3::X, [0, 1, 0]),
    Face::new(Vec3::ZERO, Vec3::X, Vec3::Z, [0, -1, 0]),
    Face::new(Vec3::Z, Vec3::X, Vec3::Y, [0, 0, 1]),
    Face::new(Vec3::ZERO, Vec3::Y, Vec3::X, [0, 0, -1]),
];

/// Каждый индекс выбирает позицию и нормаль одной вершины.
#[derive(Default)]
pub(super) struct MeshData {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

/// Строит общий меш в локальных координатах чанка. Если граней нет, возвращает `None`.
/// Пока считаем все блоки непрозрачными и сохраняем грани на стыках с частичными блоками.
pub(super) fn opaque_chunk(chunk: &Chunk) -> Option<MeshData> {
    let mut data = MeshData::default();
    for (pos, block) in chunk.iter_blocks() {
        let origin = Vec3::new(f32::from(pos.x()), f32::from(pos.y()), f32::from(pos.z()));
        let mask = block.mask();
        if mask.is_full() {
            for face in &FACES {
                let neighbor = face.neighbor_block(pos).and_then(|pos| chunk.get(pos));
                if neighbor.is_some_and(|block| block.mask().is_full()) {
                    continue;
                }
                data.push_face(origin, 1.0, face);
            }
            continue;
        }

        for voxel in mask.iter_filled() {
            let offset = Vec3::new(
                f32::from(voxel.x()),
                f32::from(voxel.y()),
                f32::from(voxel.z()),
            ) * VOXEL_SIZE;
            let voxel_origin = origin + offset;
            for face in &FACES {
                let neighbor = face.neighbor_voxel(voxel);
                if neighbor.is_some_and(|pos| mask.is_filled(pos)) {
                    continue;
                }
                data.push_face(voxel_origin, VOXEL_SIZE, face);
            }
        }
    }
    (!data.indices.is_empty()).then_some(data)
}

impl MeshData {
    fn push_face(&mut self, origin: Vec3, size: f32, face: &Face) {
        // Нормаль вычисляем по единичным рёбрам до масштабирования.
        let normal = face.u.cross(face.v);
        let p = origin + face.p * size;
        let u = face.u * size;
        let v = face.v * size;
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
    use vs_world::{
        BlockRegistry, BlockState, BlockType, CHUNK_EDGE, LocalBlockPos, LocalVoxelPos, VoxelMask,
    };

    fn registry() -> BlockRegistry {
        BlockRegistry::new(vec![
            BlockType { key: "vs:stone" },
            BlockType { key: "vs:wood" },
        ])
        .unwrap()
    }

    #[test]
    fn empty_chunk_has_no_mesh() {
        assert!(opaque_chunk(&Chunk::new()).is_none());
    }

    fn two_voxel_mesh(a: [u8; 3], b: [u8; 3]) -> Mesh {
        let stone = registry().id("vs:stone").unwrap();
        let mut mask = VoxelMask::EMPTY;
        for [x, y, z] in [a, b] {
            mask.set_filled(LocalVoxelPos::new(x, y, z).unwrap(), true);
        }
        let mut chunk = Chunk::new();
        chunk.set(
            LocalBlockPos::new(0, 0, 0).unwrap(),
            BlockState::new(stone, mask),
        );
        Mesh::from(opaque_chunk(&chunk).unwrap())
    }

    fn assert_adjacent_cubes(mesh: &Mesh, axis: usize, shared_plane: f32) {
        assert_eq!(mesh.indices().unwrap().len(), 10 * 6, "Axis {axis}");
        for triangle in mesh.triangles().unwrap() {
            assert!(
                !triangle.vertices.iter().all(|p| p[axis] == shared_plane),
                "Internal triangle on axis {axis}"
            );
        }
    }

    #[test]
    fn adjacent_voxels_omit_both_faces_on_the_shared_plane() {
        for axis in 0..3 {
            let mut neighbor = [1, 1, 1];
            neighbor[axis] = 2;
            let mesh = two_voxel_mesh([1, 1, 1], neighbor);
            assert_adjacent_cubes(&mesh, axis, 0.5);
        }
    }

    #[test]
    fn adjacent_full_blocks_of_different_types_omit_both_shared_faces() {
        let registry = registry();
        let stone = BlockState::full(registry.id("vs:stone").unwrap());
        let wood = BlockState::full(registry.id("vs:wood").unwrap());
        for axis in 0..3 {
            let mut neighbor = [1, 1, 1];
            neighbor[axis] = 2;
            let [x, y, z] = neighbor;
            let mut chunk = Chunk::new();
            chunk.set(LocalBlockPos::new(1, 1, 1).unwrap(), Some(stone));
            chunk.set(LocalBlockPos::new(x, y, z).unwrap(), Some(wood));
            let mesh = Mesh::from(opaque_chunk(&chunk).unwrap());
            assert_adjacent_cubes(&mesh, axis, 2.0);
        }
    }

    #[test]
    fn solid_chunk_has_only_six_outer_surfaces() {
        let stone = BlockState::full(registry().id("vs:stone").unwrap());
        let mut chunk = Chunk::new();
        for y in 0..CHUNK_EDGE {
            for z in 0..CHUNK_EDGE {
                for x in 0..CHUNK_EDGE {
                    chunk.set(LocalBlockPos::new(x, y, z).unwrap(), Some(stone));
                }
            }
        }

        // Проверяем площадь каждой стороны независимо от разбиения на прямоугольники.
        let mesh = Mesh::from(opaque_chunk(&chunk).unwrap());
        let edge = f32::from(CHUNK_EDGE);
        let mut areas = [[0.0; 2]; 3];
        for triangle in mesh.triangles().unwrap() {
            let [a, b, c] = triangle.vertices;
            // У осевой грани ненулевая компонента задаёт площадь треугольника и знак нормали.
            let area = (b - a).cross(c - a) * 0.5;
            for (axis, sides) in areas.iter_mut().enumerate() {
                if area[axis] == 0.0 {
                    continue;
                }
                let positive = area[axis] > 0.0;
                let plane = if positive { edge } else { 0.0 };
                assert!(triangle.vertices.iter().all(|p| p[axis] == plane));
                sides[usize::from(positive)] += area[axis].abs();
            }
        }
        assert_eq!(areas, [[edge * edge; 2]; 3]);
    }

    #[test]
    fn voxel_neighbors_do_not_wrap_at_block_boundaries() {
        for (a, b) in [
            ([3, 0, 0], [0, 0, 1]), // Конец строки X и начало следующей.
            ([0, 0, 3], [0, 1, 0]), // Конец слоя XZ и начало следующего.
            // Противоположные стороны блока по каждой оси.
            ([3, 0, 0], [0, 0, 0]),
            ([0, 3, 0], [0, 0, 0]),
            ([0, 0, 3], [0, 0, 0]),
        ] {
            let mesh = two_voxel_mesh(a, b);
            assert_eq!(mesh.indices().unwrap().len(), 12 * 6, "{a:?} and {b:?}");
        }
    }

    #[test]
    fn mixed_chunk_has_outward_faces_at_both_scales() {
        let stone = registry().id("vs:stone").unwrap();
        let mut chunk = Chunk::new();
        // Частичный блок под вторым кубом не касается его нижней грани.
        for (x, y, z) in [(0, 0, 0), (15, 3, 7)] {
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
            (Vec3::new(15.5, 3.5, 7.5), 1.0),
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
