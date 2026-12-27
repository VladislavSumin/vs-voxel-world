//! Данные воксельного мира, общие для клиента и сервера.

mod block;
mod voxel;

pub use block::{BlockRegistry, BlockRegistryError, BlockType, BlockTypeId};
pub use voxel::{LocalVoxelPos, VoxelMask};
