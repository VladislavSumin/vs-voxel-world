use crate::HeightField;
use vs_world::{BlockState, BlockTypeId, CHUNK_EDGE, Chunk, ChunkPos, LocalBlockPos};

/// Генерирует чанки по высоте поверхности независимо от соседей и порядка запросов.
pub struct TerrainGenerator {
    /// Тип блока грунта из реестра целевого мира.
    pub ground: BlockTypeId,
    /// Высота поверхности в глобальных координатах X и Z.
    pub height_field: HeightField,
}

impl TerrainGenerator {
    /// Заполняет полными блоками ячейки с глобальным Y в диапазоне `0..height`.
    /// Вызывающий код решает, когда добавить чанк в [мир](vs_world::VoxelWorld).
    pub fn generate(&self, pos: ChunkPos) -> Chunk {
        let mut chunk = Chunk::new();
        let ground = Some(BlockState::full(self.ground));
        let local =
            |x, y, z| LocalBlockPos::new(x, y, z).expect("Generated block outside the chunk");

        for z in 0..CHUNK_EDGE {
            for x in 0..CHUNK_EDGE {
                // Высота одна для всего столбца, в том числе на стыке чанков по Y.
                let base = pos.block_pos(local(x, 0, z));
                let height = i32::from(self.height_field.height_at(base.x(), base.z()));
                for y in 0..CHUNK_EDGE {
                    let global_y = base.y() + i32::from(y);
                    if (0..height).contains(&global_y) {
                        chunk.set(local(x, y, z), ground);
                    }
                }
            }
        }
        chunk
    }
}

#[cfg(test)]
mod tests {
    use super::{HeightField, TerrainGenerator};
    use vs_world::{BlockPos, BlockRegistry, BlockState, BlockType, ChunkPos, VoxelWorld};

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
        let ground = Some(BlockState::full(generator.ground));
        for (y, expected) in [(i32::MIN, None), (-1, None), (0, ground), (i32::MAX, None)] {
            let (pos, local) = BlockPos::new(i32::MIN, y, i32::MAX).split();
            assert_eq!(generator.generate(pos).get(local), expected, "y={y}");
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
