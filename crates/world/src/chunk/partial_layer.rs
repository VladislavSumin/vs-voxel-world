use super::CELLS_PER_LAYER;
use crate::VoxelMask;

const WORD_BITS: usize = u64::BITS as usize;
const PRESENCE_WORDS: usize = CELLS_PER_LAYER.div_ceil(WORD_BITS);

/// Маски частичных блоков одного горизонтального слоя XZ.
/// Каждой единице в `presence` соответствует одна маска в порядке индексов ячеек.
#[derive(Clone, Default)]
pub(super) struct PartialLayer {
    presence: [u64; PRESENCE_WORDS],
    masks: Vec<VoxelMask>,
}

impl PartialLayer {
    pub(super) fn get(&self, index: usize) -> Option<VoxelMask> {
        let (word, bit) = word_and_bit(index);
        if self.presence[word] & bit == 0 {
            return None;
        }

        Some(self.masks[self.rank(word, bit)])
    }

    pub(super) fn insert(&mut self, index: usize, mask: VoxelMask) {
        debug_assert!(!mask.is_empty() && !mask.is_full());

        let (word, bit) = word_and_bit(index);
        let rank = self.rank(word, bit);
        if self.presence[word] & bit == 0 {
            self.masks.insert(rank, mask);
            self.presence[word] |= bit;
        } else {
            self.masks[rank] = mask;
        }
    }

    pub(super) fn remove(&mut self, index: usize) -> bool {
        let (word, bit) = word_and_bit(index);
        if self.presence[word] & bit == 0 {
            return false;
        }

        // Порядок масок определяет их связь с ячейками, поэтому swap_remove не подходит.
        let rank = self.rank(word, bit);
        self.masks.remove(rank);
        self.presence[word] &= !bit;
        true
    }

    pub(super) fn is_empty(&self) -> bool {
        self.masks.is_empty()
    }

    // Rank считает единицы строго перед выбранным битом. Это индекс существующей
    // маски или позиция вставки новой. В текущем слове bit - 1 выделяет младшие биты.
    fn rank(&self, word: usize, bit: u64) -> usize {
        let mut count = (self.presence[word] & (bit - 1)).count_ones();
        for previous in &self.presence[..word] {
            count += previous.count_ones();
        }
        count as usize
    }
}

fn word_and_bit(index: usize) -> (usize, u64) {
    (index / WORD_BITS, 1_u64 << (index % WORD_BITS))
}

#[cfg(test)]
mod tests {
    use super::{CELLS_PER_LAYER, PartialLayer};
    use crate::{LocalVoxelPos, VoxelMask};

    // Два слоя по 16 позиций дают 256 разных масок для проверки порядка.
    fn mask_for(index: usize) -> VoxelMask {
        let mut mask = VoxelMask::EMPTY;
        for (y, offset) in [(0, index % 16), (1, index / 16)] {
            let pos = LocalVoxelPos::new((offset % 4) as u8, y, (offset / 4) as u8).unwrap();
            mask.set_filled(pos, true);
        }
        mask
    }

    #[test]
    fn edits_preserve_masks_across_word_boundaries() {
        let mut layer = PartialLayer::default();
        let mut expected = [None; CELLS_PER_LAYER];
        for index in [128, 63, 192, 64, 191, 127] {
            let mask = mask_for(index);
            layer.insert(index, mask);
            expected[index] = Some(mask);
        }

        layer.insert(64, mask_for(42));
        expected[64] = Some(mask_for(42));
        assert!(layer.remove(128));
        assert!(!layer.remove(128));
        expected[128] = None;

        for (index, mask) in expected.into_iter().enumerate() {
            assert_eq!(layer.get(index), mask, "index {index}");
        }
    }

    #[test]
    fn full_layer_preserves_order_when_emptied_from_the_front() {
        let mut layer = PartialLayer::default();
        for index in (0..CELLS_PER_LAYER).rev() {
            layer.insert(index, mask_for(index));
        }
        for index in 0..CELLS_PER_LAYER {
            assert_eq!(layer.get(index), Some(mask_for(index)));
        }

        for index in 0..CELLS_PER_LAYER {
            assert_eq!(layer.get(index), Some(mask_for(index)));
            assert!(layer.remove(index));
            assert_eq!(layer.get(index), None);
        }
        assert!(layer.is_empty());
    }
}
