use crate::CubeFace;

const BITS_PER_AXIS: u8 = 2;

/// Число вокселей вдоль ребра метровой ячейки.
pub const VOXELS_PER_AXIS: u8 = 1 << BITS_PER_AXIS;

const AXIS_MASK: u8 = VOXELS_PER_AXIS - 1;
const Z_SHIFT: u8 = BITS_PER_AXIS;
const Y_SHIFT: u8 = 2 * BITS_PER_AXIS;

/// Координаты вокселя внутри метровой ячейки с сеткой 4 × 4 × 4.
///
/// Порядок битов `00_YY_ZZ_XX` позволяет использовать позицию как индекс бита
/// в [`VoxelMask`]. Каждый горизонтальный слой XZ занимает 16 соседних битов.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LocalVoxelPos(u8);

impl LocalVoxelPos {
    /// Возвращает `None`, если хотя бы одна координата выходит за пределы 0..=3.
    pub const fn new(x: u8, y: u8, z: u8) -> Option<Self> {
        if x >= VOXELS_PER_AXIS || y >= VOXELS_PER_AXIS || z >= VOXELS_PER_AXIS {
            return None;
        }

        Some(Self(x | (z << Z_SHIFT) | (y << Y_SHIFT)))
    }

    pub const fn x(self) -> u8 {
        self.0 & AXIS_MASK
    }

    pub const fn y(self) -> u8 {
        self.0 >> Y_SHIFT
    }

    pub const fn z(self) -> u8 {
        (self.0 >> Z_SHIFT) & AXIS_MASK
    }

    /// Возвращает позицию соседнего вокселя через грань `face`.
    /// При выходе за пределы блока возвращает `None`.
    pub fn neighbor(self, face: CubeFace) -> Option<Self> {
        let [x, y, z] = face.step_from(self.x(), self.y(), self.z())?;
        Self::new(x, y, z)
    }

    const fn index(self) -> u8 {
        self.0
    }
}

/// Маска заполненности одной метровой ячейки. Единичный бит означает занятый воксель.
/// Материалы в маске не хранятся.
///
/// ```
/// use vs_world::{LocalVoxelPos, VoxelMask};
///
/// let pos = LocalVoxelPos::new(3, 3, 1).unwrap();
/// let mut mask = VoxelMask::EMPTY;
/// mask.set_filled(pos, true);
/// assert!(mask.is_filled(pos));
/// assert_eq!(mask.count_filled(), 1);
/// ```
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct VoxelMask(u64);

impl VoxelMask {
    pub const EMPTY: Self = Self(0);
    pub const FULL: Self = Self(u64::MAX);

    pub const fn is_empty(self) -> bool {
        self.0 == Self::EMPTY.0
    }

    pub const fn is_full(self) -> bool {
        self.0 == Self::FULL.0
    }

    pub const fn is_filled(self, pos: LocalVoxelPos) -> bool {
        self.0 & (1_u64 << pos.index()) != 0
    }

    pub const fn set_filled(&mut self, pos: LocalVoxelPos, value: bool) {
        let bit = 1_u64 << pos.index();
        if value {
            self.0 |= bit;
        } else {
            self.0 &= !bit;
        }
    }

    pub const fn count_filled(self) -> u32 {
        self.0.count_ones()
    }

    /// Возвращает занятые позиции по возрастанию индекса бита (X, затем Z, затем Y).
    /// Итератор работает с копией маски и пропускает свободные воксели.
    pub fn iter_filled(self) -> impl Iterator<Item = LocalVoxelPos> {
        let mut bits = self.0;
        std::iter::from_fn(move || {
            if bits == 0 {
                return None;
            }

            let index = bits.trailing_zeros() as u8;
            // Сбрасываем только младший установленный бит.
            bits &= bits - 1;
            Some(LocalVoxelPos(index))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{LocalVoxelPos, VoxelMask};

    #[test]
    fn packed_sizes() {
        assert_eq!(size_of::<LocalVoxelPos>(), 1);
        assert_eq!(size_of::<VoxelMask>(), 8);
    }

    #[test]
    fn positions_round_trip_in_xzy_order() {
        let mut index = 0;
        for y in 0..4 {
            for z in 0..4 {
                for x in 0..4 {
                    let pos = LocalVoxelPos::new(x, y, z).unwrap();
                    assert_eq!((pos.x(), pos.y(), pos.z()), (x, y, z));
                    assert_eq!(pos.index(), index);
                    index += 1;
                }
            }
        }
    }

    #[test]
    fn rejects_out_of_range_coordinates_on_each_axis() {
        for invalid in 4..=u8::MAX {
            assert_eq!(LocalVoxelPos::new(invalid, 0, 0), None);
            assert_eq!(LocalVoxelPos::new(0, invalid, 0), None);
            assert_eq!(LocalVoxelPos::new(0, 0, invalid), None);
        }
    }

    #[test]
    fn empty_and_full_masks() {
        assert_eq!(VoxelMask::default(), VoxelMask::EMPTY);
        assert!(VoxelMask::EMPTY.is_empty());
        assert!(!VoxelMask::EMPTY.is_full());
        assert_eq!(VoxelMask::EMPTY.count_filled(), 0);
        assert_eq!(VoxelMask::EMPTY.iter_filled().next(), None);
        assert!(VoxelMask::FULL.is_full());
        assert!(!VoxelMask::FULL.is_empty());
        assert_eq!(VoxelMask::FULL.count_filled(), 64);
        assert!(VoxelMask::FULL.iter_filled().eq((0..64).map(LocalVoxelPos)));
    }

    #[test]
    fn iter_filled_skips_gaps_in_xzy_order() {
        let positions = [
            (0, 0, 0),
            (3, 0, 0),
            (0, 0, 1),
            (3, 0, 3),
            (0, 1, 0),
            (3, 3, 3),
        ]
        .map(|(x, y, z)| LocalVoxelPos::new(x, y, z).unwrap());
        let mut mask = VoxelMask::EMPTY;
        for pos in positions {
            mask.set_filled(pos, true);
        }

        assert!(mask.iter_filled().eq(positions));
    }

    #[test]
    fn setting_and_clearing_affect_only_the_selected_voxel() {
        for index in 0..64 {
            let pos = LocalVoxelPos(index);
            let mut single = VoxelMask::EMPTY;
            let mut all_but_one = VoxelMask::FULL;
            for _ in 0..2 {
                single.set_filled(pos, true);
                all_but_one.set_filled(pos, false);
                assert_eq!(single.0, 1_u64 << index);
                assert_eq!(all_but_one.0, !(1_u64 << index));
            }
            assert!(!single.is_empty());
            assert!(!all_but_one.is_full());
            for other in (0..64).map(LocalVoxelPos) {
                assert_eq!(single.is_filled(other), other == pos);
                assert_eq!(all_but_one.is_filled(other), other != pos);
            }
        }
    }

    #[test]
    fn horizontal_layers_and_stairs() {
        let mut layer = VoxelMask::EMPTY;
        let mut lower_half = VoxelMask::EMPTY;
        let mut upper_half = VoxelMask::EMPTY;
        let mut stairs = VoxelMask::EMPTY;

        for index in 0..64 {
            let pos = LocalVoxelPos(index);
            layer.set_filled(pos, pos.y() == 0);
            lower_half.set_filled(pos, pos.y() < 2);
            upper_half.set_filled(pos, pos.y() >= 2);
            stairs.set_filled(pos, pos.y() <= pos.x());
        }

        assert_eq!(layer.0, 0x0000_0000_0000_FFFF);
        assert_eq!(layer.count_filled(), 16);
        assert_eq!(lower_half.0, 0x0000_0000_FFFF_FFFF);
        assert_eq!(lower_half.count_filled(), 32);
        assert_eq!(upper_half.0, 0xFFFF_FFFF_0000_0000);
        assert_eq!(upper_half.count_filled(), 32);
        assert_eq!(stairs.0, 0x8888_CCCC_EEEE_FFFF);
        assert_eq!(stairs.count_filled(), 40);
    }
}
