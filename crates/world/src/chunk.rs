const BITS_PER_AXIS: u8 = 4;

/// Число метровых ячеек вдоль ребра чанка.
pub const CHUNK_EDGE: u8 = 1 << BITS_PER_AXIS;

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

    /// Индекс ячейки от 0 до 4095 в порядке обхода X, затем Z, затем Y.
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

#[cfg(test)]
mod tests {
    use super::{CHUNK_EDGE, LocalBlockPos};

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
}
