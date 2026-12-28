use vs_world::{CubeFace, LocalVoxelPos, VOXELS_PER_AXIS, VoxelMask};

const _: () = assert!((VOXELS_PER_AXIS as u32).pow(2) == u16::BITS);

/// Один бит на участок грани 25 × 25 см. Индекс бита равен `a + 4 * b`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct FaceMask(u16);

impl FaceMask {
    pub(super) const EMPTY: Self = Self(0);
    pub(super) const FULL: Self = Self(u16::MAX);

    /// Берёт только крайний слой вокселей со стороны `face`.
    pub(super) fn from_voxels(mask: VoxelMask, face: CubeFace) -> Self {
        if mask.is_full() {
            return Self::FULL;
        }

        let mut bits = 0;
        for b in 0..VOXELS_PER_AXIS {
            for a in 0..VOXELS_PER_AXIS {
                if mask.is_filled(boundary_voxel(face, a, b)) {
                    bits |= 1 << (a + VOXELS_PER_AXIS * b);
                }
            }
        }
        Self(bits)
    }

    pub(super) fn visible_against(self, neighbor: Self) -> Self {
        Self(self.0 & !neighbor.0)
    }

    /// Возвращает координаты участков `(a, b)` по возрастанию номера бита.
    pub(super) fn iter_filled(self) -> impl Iterator<Item = (u8, u8)> {
        let mut bits = self.0;
        std::iter::from_fn(move || {
            if bits == 0 {
                return None;
            }
            let index = bits.trailing_zeros() as u8;
            bits &= bits - 1;
            Some((index % VOXELS_PER_AXIS, index / VOXELS_PER_AXIS))
        })
    }
}

/// Переводит координаты участка грани в позицию вокселя на краю ячейки.
/// На встречных гранях оси маски совпадают, хотя порядок рёбер зависит от нормали.
pub(super) fn boundary_voxel(face: CubeFace, a: u8, b: u8) -> LocalVoxelPos {
    const LAST: u8 = VOXELS_PER_AXIS - 1;
    match face {
        CubeFace::PosX => LocalVoxelPos::new(LAST, b, a),
        CubeFace::NegX => LocalVoxelPos::new(0, b, a),
        CubeFace::PosY => LocalVoxelPos::new(a, LAST, b),
        CubeFace::NegY => LocalVoxelPos::new(a, 0, b),
        CubeFace::PosZ => LocalVoxelPos::new(a, b, LAST),
        CubeFace::NegZ => LocalVoxelPos::new(a, b, 0),
    }
    .expect("Face coordinates outside the voxel grid")
}
