mod partial_layer;

use crate::{BlockState, BlockTypeId, CubeFace};
use partial_layer::PartialLayer;

const BITS_PER_AXIS: u8 = 4;

/// Число метровых ячеек вдоль ребра чанка.
pub const CHUNK_EDGE: u8 = 1 << BITS_PER_AXIS;

const CELLS_PER_LAYER: usize = (CHUNK_EDGE as usize).pow(2);
const CELLS_PER_CHUNK: usize = CELLS_PER_LAYER * CHUNK_EDGE as usize;
const AXIS_MASK: u16 = CHUNK_EDGE as u16 - 1;
const Z_SHIFT: u8 = BITS_PER_AXIS;
const Y_SHIFT: u8 = 2 * BITS_PER_AXIS;

/// Координаты метровой ячейки внутри чанка 16 × 16 × 16.
///
/// Порядок битов `0000_YYYY_ZZZZ_XXXX` позволяет использовать упакованное
/// значение как индекс ячейки. Каждый горизонтальный слой XZ занимает 256
/// последовательных индексов.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LocalBlockPos(u16);

/// Локальная позиция соседней ячейки после шага через грань блока.
/// Наличие данных соседнего чанка проверяет вызывающий код.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockNeighbor {
    /// Ячейка осталась в исходном чанке.
    SameChunk(LocalBlockPos),
    /// Ячейка находится в соседнем чанке по направлению шага.
    AdjacentChunk(LocalBlockPos),
}

impl LocalBlockPos {
    /// Возвращает `None`, если хотя бы одна координата выходит за пределы 0..=15.
    pub const fn new(x: u8, y: u8, z: u8) -> Option<Self> {
        if x >= CHUNK_EDGE || y >= CHUNK_EDGE || z >= CHUNK_EDGE {
            return None;
        }

        let (x, y, z) = (x as u16, y as u16, z as u16);
        Some(Self(x | (z << Z_SHIFT) | (y << Y_SHIFT)))
    }

    pub const fn x(self) -> u8 {
        (self.0 & AXIS_MASK) as u8
    }

    pub const fn y(self) -> u8 {
        (self.0 >> Y_SHIFT) as u8
    }

    pub const fn z(self) -> u8 {
        ((self.0 >> Z_SHIFT) & AXIS_MASK) as u8
    }

    /// Обходит основания всех столбцов чанка при Y = 0. Сначала меняется X, затем Z.
    pub fn iter_column_bases() -> impl Iterator<Item = Self> {
        (0..CELLS_PER_LAYER as u16).map(Self)
    }

    /// Обходит столбец вверх от текущей ячейки до верхней ячейки чанка включительно.
    /// Координаты X и Z остаются неизменными.
    pub fn iter_up(self) -> impl Iterator<Item = Self> {
        // Шаг на размер слоя XZ увеличивает только Y в упакованном индексе.
        (self.0..CELLS_PER_CHUNK as u16)
            .step_by(CELLS_PER_LAYER)
            .map(Self)
    }

    /// Делает шаг через грань `face` и возвращает позицию в координатах целевого чанка.
    /// Например, при шаге по +X из `(15, 2, 7)` попадаем в `(0, 2, 7)` соседнего чанка.
    pub fn neighbor(self, face: CubeFace) -> BlockNeighbor {
        let next = face
            .step_from(self.x(), self.y(), self.z())
            .and_then(|[x, y, z]| Self::new(x, y, z));
        match next {
            Some(pos) => BlockNeighbor::SameChunk(pos),
            None => BlockNeighbor::AdjacentChunk(self.project_onto_face(face.opposite())),
        }
    }

    /// Проецирует ячейку на грань чанка, сохраняя две другие координаты.
    const fn project_onto_face(self, face: CubeFace) -> Self {
        const X_MASK: u16 = AXIS_MASK;
        const Y_MASK: u16 = AXIS_MASK << Y_SHIFT;
        const Z_MASK: u16 = AXIS_MASK << Z_SHIFT;

        // У выбранной координаты на отрицательной грани все биты равны нулю,
        // на положительной — единице (CHUNK_EDGE - 1).
        Self(match face {
            CubeFace::PosX => self.0 | X_MASK,
            CubeFace::NegX => self.0 & !X_MASK,
            CubeFace::PosY => self.0 | Y_MASK,
            CubeFace::NegY => self.0 & !Y_MASK,
            CubeFace::PosZ => self.0 | Z_MASK,
            CubeFace::NegZ => self.0 & !Z_MASK,
        })
    }

    /// Индекс ячейки от 0 до 4095 в порядке обхода X, затем Z, затем Y.
    pub const fn index(self) -> usize {
        self.0 as usize
    }

    /// Возвращает пару `(номер слоя Y, индекс ячейки внутри слоя XZ)`.
    ///
    /// В слое 256 ячеек, поэтому остаток от деления на его размер оставляет
    /// младшие 8 бит `ZZZZ_XXXX` упакованного индекса, то есть `x + 16 × z`.
    fn layer_position(self) -> (usize, usize) {
        (usize::from(self.y()), self.index() % CELLS_PER_LAYER)
    }
}

/// Содержимое чанка 16 × 16 × 16. Все ID блоков относятся к одному реестру.
/// Маски частичных блоков хранятся отдельно по горизонтальным слоям.
///
/// Клонирование копирует все данные чанка. Для совместного чтения используйте
/// [снимок чанка](crate::VoxelWorld::snapshot_chunk).
#[derive(Clone)]
pub struct Chunk {
    blocks: Box<[Option<BlockTypeId>; CELLS_PER_CHUNK]>,
    partial: Option<Box<[PartialLayer; CHUNK_EDGE as usize]>>,
}

impl Chunk {
    /// Создаёт чанк, целиком заполненный воздухом.
    pub fn new() -> Self {
        Self {
            blocks: Box::new([None; CELLS_PER_CHUNK]),
            partial: None,
        }
    }

    /// Возвращает состояние блока или `None` для воздуха.
    pub fn get(&self, pos: LocalBlockPos) -> Option<BlockState> {
        let id = self.blocks[pos.index()]?;
        if let Some(layers) = &self.partial {
            let (y, index) = pos.layer_position();
            if let Some(mask) = layers[y].get(index) {
                return BlockState::new(id, mask);
            }
        }
        Some(BlockState::full(id))
    }

    /// Возвращает позиции и состояния полных и частичных блоков, пропуская воздух.
    ///
    /// Ячейки следуют в порядке возрастания [индекса](LocalBlockPos::index).
    /// Сначала меняется X, затем Z, затем Y. Полный обход проверяет все 4096 ячеек.
    pub fn iter_blocks(&self) -> impl Iterator<Item = (LocalBlockPos, BlockState)> {
        (0..CELLS_PER_CHUNK as u16)
            .map(LocalBlockPos)
            .filter_map(move |pos| self.get(pos).map(|block| (pos, block)))
    }

    /// Заменяет содержимое ячейки. Значение `None` очищает её.
    pub fn set(&mut self, pos: LocalBlockPos, block: Option<BlockState>) {
        self.blocks[pos.index()] = block.map(BlockState::block_type);
        let (y, index) = pos.layer_position();
        if let Some(mask) = block.map(BlockState::mask).filter(|mask| !mask.is_full()) {
            self.partial.get_or_insert_default()[y].insert(index, mask);
            return;
        }

        let Some(layers) = &mut self.partial else {
            return;
        };
        let layer = &mut layers[y];
        let removed = layer.remove(index);
        // Проверяем остальные слои только при удалении последней маски в этом слое.
        if removed && layer.is_empty() && layers.iter().all(PartialLayer::is_empty) {
            self.partial = None;
        }
    }
}

impl Default for Chunk {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{CHUNK_EDGE, Chunk, LocalBlockPos};
    use crate::{BlockRegistry, BlockState, BlockType, BlockTypeId, LocalVoxelPos, VoxelMask};

    #[test]
    fn packed_position_fits_in_two_bytes() {
        assert_eq!(size_of::<LocalBlockPos>(), 2);
    }

    #[test]
    fn positions_round_trip_in_xzy_order() {
        let mut index = 0;
        for y in 0..CHUNK_EDGE {
            for z in 0..CHUNK_EDGE {
                for x in 0..CHUNK_EDGE {
                    let pos = LocalBlockPos::new(x, y, z).unwrap();
                    assert_eq!((pos.x(), pos.y(), pos.z()), (x, y, z));
                    assert_eq!(pos.index(), index);
                    index += 1;
                }
            }
        }
        assert_eq!(index, 4096);
    }

    #[test]
    fn rejects_out_of_range_coordinates_on_each_axis() {
        for invalid in CHUNK_EDGE..=u8::MAX {
            assert_eq!(LocalBlockPos::new(invalid, 0, 0), None);
            assert_eq!(LocalBlockPos::new(0, invalid, 0), None);
            assert_eq!(LocalBlockPos::new(0, 0, invalid), None);
        }
    }

    #[test]
    fn column_bases_cover_the_bottom_layer_in_xz_order() {
        let mut bases = LocalBlockPos::iter_column_bases();
        for z in 0..CHUNK_EDGE {
            for x in 0..CHUNK_EDGE {
                assert_eq!(bases.next(), LocalBlockPos::new(x, 0, z));
            }
        }
        assert_eq!(bases.next(), None);
    }

    #[test]
    fn iter_up_includes_the_start_and_stops_at_the_top_of_the_column() {
        for (x, start_y, z) in [(0, 0, 0), (3, 7, 11), (15, 15, 15)] {
            let start = LocalBlockPos::new(x, start_y, z).unwrap();
            let mut column = start.iter_up();
            for y in start_y..CHUNK_EDGE {
                assert_eq!(column.next(), LocalBlockPos::new(x, y, z));
            }
            assert_eq!(column.next(), None);
        }
    }

    fn registry() -> BlockRegistry {
        BlockRegistry::new(vec![
            BlockType { key: "vs:stone" },
            BlockType { key: "vs:wood" },
        ])
        .unwrap()
    }

    fn single_voxel(id: BlockTypeId, x: u8) -> BlockState {
        let mut mask = VoxelMask::EMPTY;
        mask.set_filled(LocalVoxelPos::new(x, 0, 0).unwrap(), true);
        BlockState::new(id, mask).unwrap()
    }

    #[test]
    fn iter_blocks_skips_air_and_preserves_states_in_xzy_order() {
        let registry = registry();
        let stone = registry.id("vs:stone").unwrap();
        let wood = registry.id("vs:wood").unwrap();
        let pos = |x, y, z| LocalBlockPos::new(x, y, z).unwrap();
        let expected = [
            (pos(0, 0, 0), BlockState::full(stone)),
            (pos(15, 0, 0), single_voxel(wood, 1)),
            (pos(0, 0, 1), BlockState::full(wood)),
            (pos(15, 0, 15), single_voxel(stone, 3)),
            (pos(0, 1, 0), single_voxel(wood, 0)),
            (pos(15, 15, 15), single_voxel(stone, 2)),
        ];
        let mut chunk = Chunk::new();
        for &(pos, block) in expected.iter().rev() {
            chunk.set(pos, Some(block));
        }

        assert_eq!(chunk.iter_blocks().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn replacing_a_cell_updates_both_material_and_shape() {
        let registry = registry();
        let stone = registry.id("vs:stone").unwrap();
        let wood = registry.id("vs:wood").unwrap();
        let pos = LocalBlockPos::new(1, 2, 3).unwrap();
        let mut chunk = Chunk::new();
        assert_eq!(chunk.get(pos), None);

        for block in [
            Some(BlockState::full(stone)),
            Some(single_voxel(stone, 0)),
            Some(single_voxel(wood, 3)),
            Some(BlockState::full(wood)),
            None,
        ] {
            chunk.set(pos, block);
            assert_eq!(chunk.get(pos), block);
        }
        assert!(chunk.partial.is_none());
    }

    #[test]
    fn layers_keep_independent_masks_until_the_last_one_is_removed() {
        let registry = registry();
        let stone = registry.id("vs:stone").unwrap();
        let mut chunk = Chunk::default();
        let first = LocalBlockPos::new(0, 0, 0).unwrap();
        let end_of_layer = LocalBlockPos::new(15, 0, 15).unwrap();
        let next_layer = LocalBlockPos::new(0, 1, 0).unwrap();
        let last = LocalBlockPos::new(15, 15, 15).unwrap();
        let cube = Some(BlockState::full(stone));
        chunk.set(first, cube);
        assert!(chunk.partial.is_none());

        chunk.set(end_of_layer, Some(single_voxel(stone, 0)));
        chunk.set(next_layer, Some(single_voxel(stone, 1)));
        chunk.set(last, Some(single_voxel(stone, 2)));
        assert_eq!(chunk.get(first), cube);
        assert_eq!(chunk.get(end_of_layer), Some(single_voxel(stone, 0)));

        chunk.set(end_of_layer, None);
        assert_eq!(chunk.get(next_layer), Some(single_voxel(stone, 1)));
        chunk.set(next_layer, cube);
        assert_eq!(chunk.get(last), Some(single_voxel(stone, 2)));
        chunk.set(last, None);
        assert!(chunk.partial.is_none());
        assert_eq!(chunk.get(last), None);
        assert_eq!(chunk.get(next_layer), cube);
    }
}
