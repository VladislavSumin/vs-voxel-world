//! Данные и генерация воксельного мира, общие для клиента и сервера.

mod bits;
mod block;
mod chunk;
mod face;
mod generation;
mod position;
mod voxel;
mod world;
mod worlds;

pub use bits::iter_set_bits;
pub use block::{BlockRegistry, BlockRegistryError, BlockState, BlockType, BlockTypeId};
pub use chunk::{BlockNeighbor, CHUNK_EDGE, Chunk, LocalBlockPos};
pub use face::CubeFace;
pub use generation::FlatGenerator;
pub use position::{BlockPos, ChunkPos};
pub use voxel::{LocalVoxelPos, VOXELS_PER_AXIS, VoxelMask};
pub use world::{ChunkNotLoaded, VoxelWorld};
pub use worlds::{VoxelWorlds, WorldId};
