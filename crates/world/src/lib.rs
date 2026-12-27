//! Данные воксельного мира, общие для клиента и сервера.

mod block;
mod chunk;
mod voxel;

pub use block::{BlockRegistry, BlockRegistryError, BlockState, BlockType, BlockTypeId};
pub use chunk::{CHUNK_EDGE, LocalBlockPos};
pub use voxel::{LocalVoxelPos, VoxelMask};
