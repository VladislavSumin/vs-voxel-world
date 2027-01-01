use crate::load_anchor::{ChunkColumn, ChunkLoadAnchor, surface_column};
use bevy::platform::collections::HashMap;
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, binary_heap::PeekMut},
    mem,
    ops::Range,
};
use vs_world::VoxelWorld;

/// Число колонн в одной маске вдоль X.
const WIDTH: i32 = u64::BITS as i32;

/// Квадрат расстояния, Z, X. При равных расстояниях меньшие Z и X идут первыми.
type RowCandidate = Reverse<(u64, i32, i32)>;

/// Снимок задач одного мира по (номеру группы X, Z) на момент перестройки.
type RequestMasks = HashMap<(i32, i32), u64>;

/// Слияние упорядоченных по расстоянию строк. В куче хранится только
/// ближайшая доступная колонна каждой строки Z.
#[derive(Default)]
pub(super) struct PendingColumns {
    rows: BinaryHeap<RowCandidate>,
    retained: RequestMasks,
}

impl PendingColumns {
    pub(super) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// После отмены лишних задач в `in_flight` остались только колонны мира якоря.
    pub(super) fn rebuild(
        &mut self,
        target: ChunkLoadAnchor,
        world: &VoxelWorld,
        in_flight: impl Iterator<Item = ChunkColumn>,
    ) {
        let mut candidates = mem::take(&mut self.rows).into_vec();
        candidates.clear();
        {
            profiling::scope!("collect_row_candidates");

            // Сохранённая задача может встретиться далеко от начала строки.
            // Новые задачи в снимок не добавляем, поскольку к выданным X уже не вернёмся.
            self.retained.clear();
            for [pos, _] in in_flight {
                let key = (pos.x().div_euclid(WIDTH), pos.z());
                *self.retained.entry(key).or_default() |= 1 << pos.x().rem_euclid(WIDTH);
            }

            let [_, zs] = target.column_ranges();
            candidates.reserve_exact(zs.len());
            candidates
                .extend(zs.filter_map(|z| row_candidate(target, world, &self.retained, z, None)));
        }
        {
            profiling::scope!("build_row_heap");
            self.rows = BinaryHeap::from(candidates);
        }
    }

    pub(super) fn pop(
        &mut self,
        target: ChunkLoadAnchor,
        world: &VoxelWorld,
    ) -> Option<ChunkColumn> {
        let mut first = self.rows.peek_mut()?;
        let Reverse((_, z, x)) = *first;
        if let Some(next) = row_candidate(target, world, &self.retained, z, Some(x)) {
            // При освобождении PeekMut куча восстановит порядок после замены вершины.
            *first = next;
        } else {
            PeekMut::pop(first);
        }
        Some(surface_column(x, z))
    }
}

/// В строке Z слагаемое dz² постоянно, поэтому достаточно сравнивать расстояния по X.
fn row_candidate(
    target: ChunkLoadAnchor,
    world: &VoxelWorld,
    retained: &RequestMasks,
    z: i32,
    previous_x: Option<i32>,
) -> Option<RowCandidate> {
    let [center, _] = target.center_xz();
    let [xs, _] = target.column_ranges();
    // Слева ищем до left_end (исключая), справа от right_start (включая).
    // После смещения −3 ещё доступно +3, после +3 обе стороны начинаются с расстояния 4.
    let (left_end, right_start) = match previous_x {
        None => (center, center),
        Some(x) => {
            let distance = (x - center).abs();
            (
                center - distance,
                center + distance + i32::from(x >= center),
            )
        }
    };

    let right = missing_masks(world, retained, z, right_start..xs.end)
        .find_map(|(base, mask)| Some(base + mask.lowest_one()? as i32));
    // Слева нас интересуют только колонны не дальше правой. При равенстве выигрывает левая.
    let left_start = right.map_or(xs.start, |x| xs.start.max(center - (x - center)));
    let left = missing_masks(world, retained, z, left_start..left_end)
        .rev()
        .find_map(|(base, mask)| Some(base + mask.highest_one()? as i32));
    let x = left.or(right)?;
    Some(Reverse((target.distance_squared(x, z), z, x)))
}

/// Группы по 64 колонны в заданной части строки. Единица обозначает колонну,
/// в которой нужен хотя бы один слой и которую не заняла сохранённая задача.
fn missing_masks(
    world: &VoxelWorld,
    retained: &RequestMasks,
    z: i32,
    xs: Range<i32>,
) -> impl DoubleEndedIterator<Item = (i32, u64)> {
    let first = xs.start.div_euclid(WIDTH);
    // Если доступен центр строки, слева проверять нечего даже в его группе.
    let end = if xs.is_empty() {
        first
    } else {
        (xs.end - 1).div_euclid(WIDTH) + 1
    };
    (first..end).map(move |group| {
        let base = group * WIDTH;
        let [lower, upper] = surface_column(base, z);
        let loaded = world.loaded_x_mask(lower) & world.loaded_x_mask(upper);
        let skip_left = (xs.start - base).max(0);
        let skip_right = (base + WIDTH - xs.end).max(0);
        let bounds = (u64::MAX << skip_left) & (u64::MAX >> skip_right);
        let mut missing = bounds & !loaded;
        if missing != 0 {
            missing &= !retained.get(&(group, z)).copied().unwrap_or(0);
        }
        (base, missing)
    })
}
