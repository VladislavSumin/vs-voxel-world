use super::{ChunkNeighbors, opaque_chunk};
use bevy::{
    mesh::{Indices, PrimitiveTopology},
    prelude::{Mesh, Vec3},
};
use std::sync::Arc;
use vs_world::{
    BlockPos, BlockRegistry, BlockState, BlockType, CHUNK_EDGE, Chunk, ChunkPos, LocalBlockPos,
    LocalVoxelPos, VoxelMask, VoxelWorld,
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
    assert!(opaque_chunk(&Chunk::new(), &ChunkNeighbors::default()).is_none());
}

fn mesh_in_air(chunk: &Chunk) -> Mesh {
    let air = Arc::new(Chunk::new());
    Mesh::from(opaque_chunk(chunk, &ChunkNeighbors::splat(&air)).unwrap())
}

fn mesh_in_world(world: &VoxelWorld, pos: ChunkPos) -> Mesh {
    let chunk = world.get_chunk(pos).unwrap();
    let neighbors = ChunkNeighbors::from_world(world, pos);
    Mesh::from(opaque_chunk(chunk, &neighbors).unwrap())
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
    mesh_in_air(&chunk)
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
    mesh_in_air(&chunk)
}

/// Та же пара блоков на стыке чанков. Разные поперечные координаты
/// позволяют заметить перестановку осей при переходе через границу.
fn adjacent_blocks_across_chunks(axis: usize, lower: VoxelMask, upper: VoxelMask) -> Mesh {
    let registry = registry();
    let mut world = VoxelWorld::new();
    let mut add_block = |layer, block| {
        let mut coords = [2, 7, 11];
        coords[axis] = layer;
        let [x, y, z] = coords;
        let (pos, local) = BlockPos::new(x, y, z).split();
        let mut chunk = Chunk::new();
        chunk.set(local, block);
        assert!(world.try_insert_chunk(pos, chunk).is_ok());
        let origin = Vec3::from([local.x(), local.y(), local.z()].map(f32::from));
        (pos, origin)
    };
    let (a, origin_a) = add_block(-1, BlockState::new(registry.id("vs:stone").unwrap(), lower));
    let (b, origin_b) = add_block(0, BlockState::new(registry.id("vs:wood").unwrap(), upper));

    // Совмещаем локальные меши в тех же координатах, что и в adjacent_blocks().
    let mut mesh = mesh_in_world(&world, a).translated_by(-origin_a);
    let other = mesh_in_world(&world, b).translated_by(Vec3::AXES[axis] - origin_b);
    mesh.merge(&other).unwrap();
    mesh
}

#[test]
fn adjacent_full_blocks_of_different_types_omit_both_shared_faces() {
    for axis in 0..3 {
        for build in [adjacent_blocks, adjacent_blocks_across_chunks] {
            let mesh = build(axis, VoxelMask::FULL, VoxelMask::FULL);
            assert_adjacent_cubes(&mesh, axis, 1.0);
        }
    }
}

fn triangles_on_plane(mesh: &Mesh, axis: usize, plane: f32) -> impl Iterator<Item = [Vec3; 3]> {
    mesh.triangles()
        .unwrap()
        .map(|triangle| triangle.vertices)
        .filter(move |vertices| vertices.iter().all(|p| p[axis] == plane))
}

#[test]
fn slab_hides_half_a_side_and_the_entire_top_of_a_full_block() {
    let mut slab = VoxelMask::EMPTY;
    for pos in VoxelMask::FULL.iter_filled() {
        slab.set_filled(pos, pos.y() < 2);
    }

    for build in [adjacent_blocks, adjacent_blocks_across_chunks] {
        let beside = build(0, VoxelMask::FULL, slab);
        let mut area = 0.0;
        for [a, b, c] in triangles_on_plane(&beside, 0, 1.0) {
            assert!([a, b, c].iter().all(|p| p.y >= 0.5));
            let cross = (b - a).cross(c - a);
            assert!(cross.x > 0.0);
            area += cross.x * 0.5;
        }
        assert_eq!(area, 0.5);

        let above = build(1, VoxelMask::FULL, slab);
        assert!(triangles_on_plane(&above, 1, 1.0).next().is_none());
    }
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

        for build in [adjacent_blocks, adjacent_blocks_across_chunks] {
            let mesh = build(axis, lower, upper);
            let mut counts = [0; 2];
            for [a, b, c] in triangles_on_plane(&mesh, axis, 1.0) {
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
}

#[test]
fn corner_voxel_skips_only_faces_toward_unloaded_chunks() {
    let stone = registry().id("vs:stone").unwrap();
    let mut mask = VoxelMask::EMPTY;
    mask.set_filled(LocalVoxelPos::new(0, 0, 0).unwrap(), true);
    let mut chunk = Chunk::new();
    chunk.set(
        LocalBlockPos::new(0, 0, 0).unwrap(),
        BlockState::new(stone, mask),
    );
    let mut world = VoxelWorld::new();
    let pos = ChunkPos::new(0, 0, 0).unwrap();
    let neg_z = ChunkPos::new(0, 0, -1).unwrap();
    assert!(world.try_insert_chunk(pos, chunk).is_ok());
    assert!(world.try_insert_chunk(neg_z, Chunk::new()).is_ok());

    // Открыты три грани внутри блока и одна на стыке с пустым чанком по −Z.
    let mesh = mesh_in_world(&world, pos);
    assert_eq!(mesh.triangles().unwrap().count(), 8);
    let outer = [0, 1, 2].map(|axis| triangles_on_plane(&mesh, axis, 0.0).count());
    assert_eq!(outer, [0, 0, 2]);
}

#[test]
fn solid_chunk_only_exposes_surfaces_next_to_known_air() {
    let stone = BlockState::full(registry().id("vs:stone").unwrap());
    let mut chunk = Chunk::new();
    for y in 0..CHUNK_EDGE {
        for z in 0..CHUNK_EDGE {
            for x in 0..CHUNK_EDGE {
                chunk.set(LocalBlockPos::new(x, y, z).unwrap(), Some(stone));
            }
        }
    }

    let chunk = Arc::new(chunk);
    assert!(opaque_chunk(&chunk, &ChunkNeighbors::default()).is_none());
    assert!(opaque_chunk(&chunk, &ChunkNeighbors::splat(&chunk)).is_none());

    // Проверяем площадь каждой стороны независимо от разбиения на прямоугольники.
    let mesh = mesh_in_air(&chunk);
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

    let mesh = mesh_in_air(&chunk);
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
