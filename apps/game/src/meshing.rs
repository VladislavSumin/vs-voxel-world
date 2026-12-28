mod face_mask;
mod mesh_data;
mod neighbors;
#[cfg(test)]
mod tests;

use bevy::prelude::Vec3;
use face_mask::{FaceMask, boundary_voxel};
pub(super) use mesh_data::MeshData;
pub(super) use neighbors::ChunkNeighbors;
use vs_world::{
    BlockNeighbor, Chunk, CubeFace, LocalBlockPos, LocalVoxelPos, VOXELS_PER_AXIS, VoxelMask,
};

const VOXEL_SIZE: f32 = 1.0 / VOXELS_PER_AXIS as f32;

/// Строит общий меш в локальных координатах чанка. Если граней нет, возвращает `None`.
/// Все блоки считаем непрозрачными. Грани со стороны незагруженных соседей пропускаем.
pub(super) fn opaque_chunk(chunk: &Chunk, neighbors: &ChunkNeighbors<'_>) -> Option<MeshData> {
    let mut data = MeshData::default();
    for (pos, block) in chunk.iter_blocks() {
        let origin = Vec3::new(f32::from(pos.x()), f32::from(pos.y()), f32::from(pos.z()));
        let mask = block.mask();
        if !mask.is_full() {
            mesh_block_interior(&mut data, origin, mask);
        }
        mesh_block_boundary(&mut data, chunk, neighbors, pos, origin, mask);
    }
    (!data.is_empty()).then_some(data)
}

/// Внутри ячейки строим грани между занятым вокселем и свободным.
fn mesh_block_interior(data: &mut MeshData, origin: Vec3, mask: VoxelMask) {
    for voxel in mask.iter_filled() {
        let corner = voxel_origin(origin, voxel);
        for face in CubeFace::ALL {
            if voxel.neighbor(face).is_some_and(|pos| !mask.is_filled(pos)) {
                data.push_face(corner, VOXEL_SIZE, face);
            }
        }
    }
}

/// На границе ячейки сравниваем два прилегающих к ней слоя вокселей.
fn mesh_block_boundary(
    data: &mut MeshData,
    chunk: &Chunk,
    neighbors: &ChunkNeighbors<'_>,
    pos: LocalBlockPos,
    origin: Vec3,
    mask: VoxelMask,
) {
    for face in CubeFace::ALL {
        let current = FaceMask::from_voxels(mask, face);
        if current == FaceMask::EMPTY {
            continue;
        }
        let Some(neighbor) = neighbor_face_mask(chunk, neighbors, pos, face) else {
            continue;
        };
        let visible = current.visible_against(neighbor);
        if mask.is_full() && visible == FaceMask::FULL {
            data.push_face(origin, 1.0, face);
            continue;
        }
        for (a, b) in visible.iter_filled() {
            let corner = voxel_origin(origin, boundary_voxel(face, a, b));
            data.push_face(corner, VOXEL_SIZE, face);
        }
    }
}

/// Возвращает маску встречной стороны. Для воздуха она пустая,
/// а при отсутствии данных соседнего чанка возвращаем `None`.
fn neighbor_face_mask(
    chunk: &Chunk,
    neighbors: &ChunkNeighbors<'_>,
    pos: LocalBlockPos,
    face: CubeFace,
) -> Option<FaceMask> {
    let block = match pos.neighbor(face) {
        BlockNeighbor::SameChunk(next) => chunk.get(next),
        BlockNeighbor::AdjacentChunk(next) => neighbors.get(face)?.get(next),
    };
    Some(block.map_or(FaceMask::EMPTY, |block| {
        FaceMask::from_voxels(block.mask(), face.opposite())
    }))
}

fn voxel_origin(origin: Vec3, voxel: LocalVoxelPos) -> Vec3 {
    let offset = Vec3::new(
        f32::from(voxel.x()),
        f32::from(voxel.y()),
        f32::from(voxel.z()),
    );
    origin + offset * VOXEL_SIZE
}
