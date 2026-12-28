use bevy::{
    asset::RenderAssetUsages,
    mesh::{Indices, PrimitiveTopology},
    prelude::{Mesh, Vec3},
};
use vs_world::{Chunk, LocalBlockPos, LocalVoxelPos, VOXELS_PER_AXIS, VoxelMask};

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

    /// Переводит координаты участка грани в позицию вокселя на краю ячейки.
    /// На встречных гранях оси маски совпадают, хотя порядок рёбер зависит от нормали.
    fn boundary_voxel(&self, a: u8, b: u8) -> LocalVoxelPos {
        const LAST: u8 = VOXELS_PER_AXIS - 1;
        match self.step {
            [1, 0, 0] => LocalVoxelPos::new(LAST, b, a),
            [-1, 0, 0] => LocalVoxelPos::new(0, b, a),
            [0, 1, 0] => LocalVoxelPos::new(a, LAST, b),
            [0, -1, 0] => LocalVoxelPos::new(a, 0, b),
            [0, 0, 1] => LocalVoxelPos::new(a, b, LAST),
            [0, 0, -1] => LocalVoxelPos::new(a, b, 0),
            _ => unreachable!("Invalid face direction"),
        }
        .expect("Face coordinates outside the voxel grid")
    }
}

const FACE_PAIRS: [[Face; 2]; 3] = [
    [
        Face::new(Vec3::X, Vec3::Y, Vec3::Z, [1, 0, 0]),
        Face::new(Vec3::ZERO, Vec3::Z, Vec3::Y, [-1, 0, 0]),
    ],
    [
        Face::new(Vec3::Y, Vec3::Z, Vec3::X, [0, 1, 0]),
        Face::new(Vec3::ZERO, Vec3::X, Vec3::Z, [0, -1, 0]),
    ],
    [
        Face::new(Vec3::Z, Vec3::X, Vec3::Y, [0, 0, 1]),
        Face::new(Vec3::ZERO, Vec3::Y, Vec3::X, [0, 0, -1]),
    ],
];

/// Один бит на участок грани 25 × 25 см. Индекс бита равен `a + 4 * b`.
#[derive(Clone, Copy, PartialEq, Eq)]
struct FaceMask(u16);

const _: () = assert!((VOXELS_PER_AXIS as u32).pow(2) == u16::BITS);

impl FaceMask {
    const EMPTY: Self = Self(0);
    const FULL: Self = Self(u16::MAX);

    /// Берёт только крайний слой вокселей со стороны `face`.
    fn from_voxels(mask: VoxelMask, face: &Face) -> Self {
        if mask.is_full() {
            return Self::FULL;
        }
        if mask.is_empty() {
            return Self::EMPTY;
        }

        let mut bits = 0;
        for b in 0..VOXELS_PER_AXIS {
            for a in 0..VOXELS_PER_AXIS {
                if mask.is_filled(face.boundary_voxel(a, b)) {
                    bits |= 1 << (a + VOXELS_PER_AXIS * b);
                }
            }
        }
        Self(bits)
    }

    fn visible_against(self, neighbor: Self) -> Self {
        Self(self.0 & !neighbor.0)
    }

    /// Возвращает координаты участков `(a, b)` по возрастанию номера бита.
    fn iter_filled(self) -> impl Iterator<Item = (u8, u8)> {
        let mut bits = self.0;
        std::iter::from_fn(move || {
            if bits == 0 {
                return None;
            }
            let index = bits.trailing_zeros() as u8;
            bits &= bits - 1;
            Some((index % VOXELS_PER_AXIS, index / VOXELS_PER_AXIS))
        })
    }
}

/// Каждый индекс выбирает позицию и нормаль одной вершины.
#[derive(Default)]
pub(super) struct MeshData {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

/// Строит общий меш в локальных координатах чанка. Если граней нет, возвращает `None`.
/// Пока считаем все блоки непрозрачными и сохраняем поверхности на границе чанка.
pub(super) fn opaque_chunk(chunk: &Chunk) -> Option<MeshData> {
    let mut data = MeshData::default();
    for (pos, block) in chunk.iter_blocks() {
        let origin = Vec3::new(f32::from(pos.x()), f32::from(pos.y()), f32::from(pos.z()));
        let mask = block.mask();
        if !mask.is_full() {
            mesh_block_interior(&mut data, origin, mask);
        }
        mesh_block_boundary(&mut data, chunk, pos, origin, mask);
    }
    (!data.indices.is_empty()).then_some(data)
}

fn voxel_origin(origin: Vec3, voxel: LocalVoxelPos) -> Vec3 {
    let offset = Vec3::new(
        f32::from(voxel.x()),
        f32::from(voxel.y()),
        f32::from(voxel.z()),
    );
    origin + offset * VOXEL_SIZE
}

/// Внутри ячейки строим грани между занятым вокселем и свободным.
fn mesh_block_interior(data: &mut MeshData, origin: Vec3, mask: VoxelMask) {
    for voxel in mask.iter_filled() {
        let corner = voxel_origin(origin, voxel);
        for face in FACE_PAIRS.iter().flatten() {
            let neighbor = face.neighbor_voxel(voxel);
            if neighbor.is_some_and(|pos| !mask.is_filled(pos)) {
                data.push_face(corner, VOXEL_SIZE, face);
            }
        }
    }
}

/// На границе ячейки сравниваем два прилегающих к ней слоя вокселей.
fn mesh_block_boundary(
    data: &mut MeshData,
    chunk: &Chunk,
    pos: LocalBlockPos,
    origin: Vec3,
    mask: VoxelMask,
) {
    for (face, opposite) in FACE_PAIRS.iter().flat_map(|[a, b]| [(a, b), (b, a)]) {
        let current = FaceMask::from_voxels(mask, face);
        if current == FaceMask::EMPTY {
            continue;
        }
        let neighbor = face
            .neighbor_block(pos)
            .and_then(|pos| chunk.get(pos))
            .map_or(VoxelMask::EMPTY, |block| block.mask());
        let visible = current.visible_against(FaceMask::from_voxels(neighbor, opposite));
        if mask.is_full() && visible == FaceMask::FULL {
            data.push_face(origin, 1.0, face);
            continue;
        }
        for (a, b) in visible.iter_filled() {
            let corner = voxel_origin(origin, face.boundary_voxel(a, b));
            data.push_face(corner, VOXEL_SIZE, face);
        }
    }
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

    fn adjacent_blocks(axis: usize, lower: VoxelMask, upper: VoxelMask) -> Mesh {
        let registry = registry();
        let stone = registry.id("vs:stone").unwrap();
        let wood = registry.id("vs:wood").unwrap();
        let mut neighbor = [0, 0, 0];
        neighbor[axis] = 1;
        let [x, y, z] = neighbor;
        let mut chunk = Chunk::new();
        chunk.set(
            LocalBlockPos::new(0, 0, 0).unwrap(),
            BlockState::new(stone, lower),
        );
        chunk.set(
            LocalBlockPos::new(x, y, z).unwrap(),
            BlockState::new(wood, upper),
        );
        Mesh::from(opaque_chunk(&chunk).unwrap())
    }

    #[test]
    fn adjacent_full_blocks_of_different_types_omit_both_shared_faces() {
        for axis in 0..3 {
            let mesh = adjacent_blocks(axis, VoxelMask::FULL, VoxelMask::FULL);
            assert_adjacent_cubes(&mesh, axis, 1.0);
        }
    }

    fn shared_triangles(mesh: &Mesh, axis: usize) -> impl Iterator<Item = [Vec3; 3]> {
        mesh.triangles()
            .unwrap()
            .map(|triangle| triangle.vertices)
            .filter(move |vertices| vertices.iter().all(|p| p[axis] == 1.0))
    }

    #[test]
    fn slab_hides_half_a_side_and_the_entire_top_of_a_full_block() {
        let mut slab = VoxelMask::EMPTY;
        for pos in VoxelMask::FULL.iter_filled() {
            slab.set_filled(pos, pos.y() < 2);
        }

        let beside = adjacent_blocks(0, VoxelMask::FULL, slab);
        let mut area = 0.0;
        for [a, b, c] in shared_triangles(&beside, 0) {
            assert!([a, b, c].iter().all(|p| p.y >= 0.5));
            let cross = (b - a).cross(c - a);
            assert!(cross.x > 0.0);
            area += cross.x * 0.5;
        }
        assert_eq!(area, 0.5);

        let above = adjacent_blocks(1, VoxelMask::FULL, slab);
        assert!(shared_triangles(&above, 1).next().is_none());
    }

    #[test]
    fn asymmetric_neighbors_keep_only_exposed_patches_in_both_directions() {
        for axis in 0..3 {
            // Поворачиваем одну и ту же пару блоков вдоль X, Y и Z.
            let voxel = |layer, u, v| {
                let mut coords = [layer, u, v];
                coords.rotate_right(axis);
                let [x, y, z] = coords;
                LocalVoxelPos::new(x, y, z).unwrap()
            };
            let mut lower = VoxelMask::EMPTY;
            let mut upper = VoxelMask::EMPTY;
            lower.set_filled(voxel(3, 1, 2), true);
            upper.set_filled(voxel(0, 1, 2), true);
            lower.set_filled(voxel(3, 0, 1), true);
            upper.set_filled(voxel(0, 3, 2), true);

            let mesh = adjacent_blocks(axis, lower, upper);
            let mut counts = [0; 2];
            for [a, b, c] in shared_triangles(&mesh, axis) {
                let center = (a.min(b).min(c) + a.max(b).max(c)) * 0.5;
                let mut coords = center.to_array();
                coords.rotate_left(axis);
                let normal = (b - a).cross(c - a) * 16.0;
                if normal == Vec3::AXES[axis] {
                    assert_eq!(coords, [1.0, 0.125, 0.375]);
                    counts[0] += 1;
                } else {
                    assert_eq!(normal, -Vec3::AXES[axis]);
                    assert_eq!(coords, [1.0, 0.875, 0.625]);
                    counts[1] += 1;
                }
            }
            assert_eq!(counts, [2, 2], "Axis {axis}");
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
