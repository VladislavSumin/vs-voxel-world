use crate::HeightField;
use vs_world::{BlockState, BlockTypeId, Chunk, ChunkPos, LocalBlockPos};

/// Генерирует чанки по высоте поверхности независимо от соседей и порядка запросов.
#[derive(Clone)]
pub struct TerrainGenerator {
    /// Тип блока грунта из реестра целевого мира.
    pub ground: BlockTypeId,
    /// Высота поверхности в глобальных координатах X и Z.
    pub height_field: HeightField,
}

impl TerrainGenerator {
    /// Заполняет полными блоками ячейки с глобальным Y в диапазоне `0..height`.
    /// Для чанков ниже нулевой отметки сразу возвращает пустой чанк.
    /// Вызывающий код решает, когда добавить чанк в [мир](vs_world::VoxelWorld).
    pub fn generate(&self, pos: ChunkPos) -> Chunk {
        let mut chunk = Chunk::new();
        if pos.y() < 0 {
            return chunk;
        }

        let ground = Some(BlockState::full(self.ground));
        for bottom in LocalBlockPos::iter_column_bases() {
            let base = pos.block_pos(bottom);
            let height = i32::from(self.height_field.height_at(base.x(), base.z()));

            for local in bottom.iter_up() {
                let global_y = base.y() + i32::from(local.y());
                if global_y < height {
                    chunk.set(local, ground);
                }
            }
        }
        chunk
    }
}

#[cfg(test)]
mod tests {
    use super::{HeightField, TerrainGenerator};
    use vs_world::{
        BlockPos, BlockRegistry, BlockState, BlockType, ChunkPos, LocalBlockPos, VoxelWorld,
    };

    fn generator() -> TerrainGenerator {
        let registry = BlockRegistry::new(vec![BlockType { key: "vs:stone" }]).unwrap();
        TerrainGenerator {
            ground: registry.id("vs:stone").unwrap(),
            height_field: HeightField { seed: -7 },
        }
    }

    #[test]
    fn ground_follows_the_height_field_across_chunk_boundaries() {
        let generator = generator();
        let mut world = VoxelWorld::new();
        // Восемь чанков сходятся в точке (0, 128, 0).
        for cx in [-1, 0] {
            for cz in [-1, 0] {
                for cy in [7, 8] {
                    let pos = ChunkPos::new(cx, cy, cz).unwrap();
                    assert!(world.try_insert_chunk(pos, generator.generate(pos)).is_ok());
                }
            }
        }

        let ground = BlockState::full(generator.ground);
        for z in -16..16 {
            for x in -16..16 {
                let height = i32::from(generator.height_field.height_at(x, z));
                for y in 112..144 {
                    let pos = BlockPos::new(x, y, z);
                    let expected = (y < height).then_some(ground);
                    assert_eq!(world.get_block(pos), Ok(expected), "{pos:?}");
                }
            }
        }
    }

    #[test]
    fn ground_starts_at_zero_even_at_world_limits() {
        let generator = generator();
        for y in [i32::MIN, -1, i32::MAX] {
            let (pos, _) = BlockPos::new(i32::MIN, y, i32::MAX).split();
            assert_eq!(generator.generate(pos).iter_blocks().next(), None, "y={y}");
        }

        let (pos, _) = BlockPos::new(i32::MIN, 0, i32::MAX).split();
        let chunk = generator.generate(pos);
        let ground = Some(BlockState::full(generator.ground));
        for local in LocalBlockPos::iter_column_bases() {
            assert_eq!(chunk.get(local), ground, "{local:?}");
        }
    }

    #[test]
    fn chunk_contents_are_independent_of_generation_order() {
        let generator = generator();
        let positions = [(-1, 7, 0), (0, 7, 0), (0, 8, 0), (0, 8, -1)]
            .map(|(x, y, z)| ChunkPos::new(x, y, z).unwrap());
        let chunks = positions.map(|pos| generator.generate(pos));
        for (pos, original) in positions.into_iter().zip(chunks).rev() {
            let repeated = generator.generate(pos);
            assert!(original.iter_blocks().eq(repeated.iter_blocks()), "{pos:?}");
        }
    }
}
