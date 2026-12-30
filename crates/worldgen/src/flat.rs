use vs_world::{BlockState, BlockTypeId, CHUNK_EDGE, Chunk, ChunkPos, LocalBlockPos};

/// Генератор плоского мира с грунтом от нулевой отметки до заданной высоты.
///
/// Каждый чанк строится независимо от соседей и порядка запросов.
/// Вызывающий код решает, когда добавить результат в [мир](vs_world::VoxelWorld).
pub struct FlatGenerator {
    /// Тип блока грунта из реестра целевого мира.
    pub ground: BlockTypeId,
    /// Число заполненных метровых слоёв. При нуле все чанки пусты.
    pub height: u16,
}

impl FlatGenerator {
    /// Заполняет полными блоками слои с глобальной координатой Y в диапазоне
    /// `0..height`. За пределами этого диапазона ячейки остаются пустыми.
    pub fn generate(&self, pos: ChunkPos) -> Chunk {
        let mut chunk = Chunk::new();
        let ground = Some(BlockState::full(self.ground));
        let filled_layers = 0..i32::from(self.height);
        let local =
            |x, y, z| LocalBlockPos::new(x, y, z).expect("Generated block outside the chunk");

        for y in 0..CHUNK_EDGE {
            // Глобальная высота одинакова для всех ячеек горизонтального слоя.
            let global_y = pos.block_pos(local(0, y, 0)).y();
            if !filled_layers.contains(&global_y) {
                continue;
            }
            for z in 0..CHUNK_EDGE {
                for x in 0..CHUNK_EDGE {
                    chunk.set(local(x, y, z), ground);
                }
            }
        }
        chunk
    }
}

#[cfg(test)]
mod tests {
    use super::FlatGenerator;
    use vs_world::{
        BlockPos, BlockRegistry, BlockState, BlockType, BlockTypeId, CHUNK_EDGE, ChunkPos,
    };

    fn stone() -> BlockTypeId {
        let registry = BlockRegistry::new(vec![BlockType { key: "vs:stone" }]).unwrap();
        registry.id("vs:stone").unwrap()
    }

    #[test]
    fn flat_ground_fills_only_layers_between_zero_and_the_surface() {
        let ground = stone();
        let layer_size = usize::from(CHUNK_EDGE).pow(2);
        // Для чанка, содержащего указанный Y, задаём число полных слоёв снизу.
        for (height, y, layers) in [
            (128, i32::MIN, 0),
            (128, -1, 0),
            (0, 0, 0),
            (128, 0, CHUNK_EDGE),
            (128, 127, CHUNK_EDGE),
            (128, 128, 0),
            (129, 128, 1),
            (u16::MAX, i32::from(u16::MAX), CHUNK_EDGE - 1),
            (128, i32::MAX, 0),
        ] {
            let (pos, _) = BlockPos::new(i32::MIN, y, i32::MAX).split();
            let chunk = FlatGenerator { ground, height }.generate(pos);
            let mut count = 0;
            for (local, block) in chunk.iter_blocks() {
                assert!(
                    local.y() < layers,
                    "height={height}, y={y}, local={local:?}"
                );
                assert_eq!(block, BlockState::full(ground));
                count += 1;
            }
            assert_eq!(
                count,
                usize::from(layers) * layer_size,
                "height={height}, y={y}"
            );
        }
    }

    #[test]
    fn chunk_contents_are_independent_of_generation_order() {
        let generator = FlatGenerator {
            ground: stone(),
            height: 129,
        };
        let positions = [7, 8, 9].map(|y| ChunkPos::new(-1, y, 2).unwrap());
        let chunks = positions.map(|pos| generator.generate(pos));
        for (pos, original) in positions.into_iter().zip(chunks).rev() {
            let repeated = generator.generate(pos);
            assert!(original.iter_blocks().eq(repeated.iter_blocks()), "{pos:?}");
        }
    }
}
