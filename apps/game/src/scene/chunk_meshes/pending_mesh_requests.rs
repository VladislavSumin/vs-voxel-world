use bevy::platform::collections::{HashMap, hash_map::Entry};
use std::{
    cmp::{Ordering, Reverse},
    collections::{BTreeSet, BinaryHeap, binary_heap::PeekMut},
    iter, mem,
};
use vs_world::{ChunkPos, WorldId};
use vs_world_streaming::ChunkLoadAnchor;

/// Одна строка вдоль X в одном слое одного мира.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Row {
    world: WorldId,
    z: i32,
    y: i32,
}

impl Row {
    fn new(world: WorldId, pos: ChunkPos) -> Self {
        Self {
            world,
            z: pos.z(),
            y: pos.y(),
        }
    }

    fn candidate(self, xs: &BTreeSet<i32>, anchor: Option<ChunkLoadAnchor>) -> Reverse<Candidate> {
        let (x, distance_squared) = match anchor.filter(|a| a.world() == self.world) {
            Some(anchor) => {
                // В строке dz² постоянно. При равенстве расстояний min_by_key
                // оставляет первого кандидата, поэтому начинаем слева.
                let [center, _] = anchor.center_xz();
                let left = xs.range(..center).next_back();
                let right = xs.range(center..).next();
                let x = left
                    .into_iter()
                    .chain(right)
                    .copied()
                    .min_by_key(|&x| center.abs_diff(x))
                    .expect("Empty mesh request row");
                (x, anchor.distance_squared(x, self.z))
            }
            // У остальных миров одинаковый приоритет после всех колонн мира якоря.
            None => (*xs.first().expect("Empty mesh request row"), u64::MAX),
        };
        Reverse(Candidate {
            row: self,
            x,
            distance_squared,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Candidate {
    row: Row,
    x: i32,
    distance_squared: u64,
}

impl Candidate {
    fn priority(self) -> (u64, i32, i32, i32, u32) {
        (
            self.distance_squared,
            self.row.z,
            self.x,
            self.row.y,
            self.row.world.get(),
        )
    }
}

impl Ord for Candidate {
    fn cmp(&self, other: &Self) -> Ordering {
        self.priority().cmp(&other.priority())
    }
}

impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Ожидающие адреса хранятся только в непустых строках. Куча нужна на время
/// выдачи одной порции, между порциями сохраняем её буфер.
#[derive(Default)]
pub(super) struct PendingMeshRequests {
    rows: HashMap<Row, BTreeSet<i32>>,
    candidates: BinaryHeap<Reverse<Candidate>>,
}

impl PendingMeshRequests {
    pub(super) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub(super) fn insert(&mut self, (world, pos): (WorldId, ChunkPos)) {
        self.rows
            .entry(Row::new(world, pos))
            .or_default()
            .insert(pos.x());
    }

    pub(super) fn contains(&self, (world, pos): (WorldId, ChunkPos)) -> bool {
        self.rows
            .get(&Row::new(world, pos))
            .is_some_and(|xs| xs.contains(&pos.x()))
    }

    pub(super) fn remove(&mut self, (world, pos): (WorldId, ChunkPos)) {
        remove_x(&mut self.rows, Row::new(world, pos), pos.x());
    }

    /// Удаляет только адреса, полученные через итератор. Для следующей порции
    /// заново выбираем начала строк с учётом сдвига якоря и новых запросов.
    pub(super) fn extract_nearest(
        &mut self,
        anchor: Option<ChunkLoadAnchor>,
    ) -> impl Iterator<Item = (WorldId, ChunkPos)> {
        profiling::scope!("prepare_mesh_rows");

        let mut candidates = mem::take(&mut self.candidates).into_vec();
        candidates.clear();
        candidates.extend(self.rows.iter().map(|(&row, xs)| row.candidate(xs, anchor)));
        self.candidates = BinaryHeap::from(candidates);

        iter::from_fn(move || {
            let mut first = self.candidates.peek_mut()?;
            let Reverse(Candidate { row, x, .. }) = *first;
            if let Some(xs) = remove_x(&mut self.rows, row, x) {
                *first = row.candidate(xs, anchor);
            } else {
                PeekMut::pop(first);
            }
            let pos = ChunkPos::new(x, row.y, row.z).expect("Mesh request outside the chunk grid");
            Some((row.world, pos))
        })
    }
}

/// После удаления запроса возвращает оставшиеся X для выбора следующего кандидата.
fn remove_x(rows: &mut HashMap<Row, BTreeSet<i32>>, row: Row, x: i32) -> Option<&BTreeSet<i32>> {
    let Entry::Occupied(mut entry) = rows.entry(row) else {
        return None;
    };
    entry.get_mut().remove(&x);
    if entry.get().is_empty() {
        entry.remove();
        None
    } else {
        Some(entry.into_mut())
    }
}

#[cfg(test)]
mod tests {
    use super::PendingMeshRequests;
    use vs_world::{BlockPos, ChunkPos, WorldId};
    use vs_world_streaming::ChunkLoadAnchor;

    const EARTH: WorldId = WorldId::new(1).unwrap();
    const MOON: WorldId = WorldId::new(2).unwrap();

    #[test]
    fn nearest_requests_match_full_sort_across_layers_and_worlds() {
        let center = ChunkPos::new(-2, 8, 1).unwrap();
        let anchor = ChunkLoadAnchor::around(MOON, center, 6);
        let mut expected = Vec::new();
        for world in [EARTH, MOON] {
            for z in [-3, 0, 1, 2, 7] {
                for x in [-8, -4, -3, -2, -1, 0, 4] {
                    for y in [8, 7] {
                        expected.push((world, ChunkPos::new(x, y, z).unwrap()));
                    }
                }
            }
        }
        // Даже самые далёкие чанки мира якоря идут перед другими мирами.
        for limit in [i32::MIN, i32::MAX] {
            expected.push((MOON, BlockPos::new(limit, 0, limit).split().0));
        }
        let mut pending = PendingMeshRequests::default();
        for &address in &expected {
            pending.insert(address);
        }

        expected.sort_unstable_by_key(|&(world, pos)| {
            let distance = if world == MOON {
                let dx = i64::from(pos.x() - center.x());
                let dz = i64::from(pos.z() - center.z());
                dx * dx + dz * dz
            } else {
                i64::MAX
            };
            (distance, pos.z(), pos.x(), pos.y(), world.get())
        });
        assert_eq!(
            pending.extract_nearest(Some(anchor)).collect::<Vec<_>>(),
            expected
        );
        assert!(pending.is_empty());
    }

    #[test]
    fn partial_extraction_preserves_requests_across_anchor_changes() {
        let left = (EARTH, ChunkPos::new(-4, 7, 0).unwrap());
        let middle = (EARTH, ChunkPos::new(0, 7, 0).unwrap());
        let right = (EARTH, ChunkPos::new(4, 7, 0).unwrap());
        let other = (MOON, middle.1);
        let mut pending = PendingMeshRequests::default();
        for address in [left, middle, right, other, middle] {
            pending.insert(address);
        }

        let anchor = ChunkLoadAnchor::around(EARTH, left.1, 8);
        assert_eq!(pending.extract_nearest(Some(anchor)).next(), Some(left));
        let moved = anchor.with_center(right.1);
        assert_eq!(pending.extract_nearest(Some(moved)).next(), Some(right));

        pending.insert(left);
        pending.remove(middle);
        assert_eq!(
            pending
                .extract_nearest(Some(ChunkLoadAnchor::around(MOON, other.1, 8)))
                .next(),
            Some(other)
        );
        pending.insert(middle);
        pending.insert(other);
        assert!(pending.extract_nearest(None).eq([left, middle, other]));
        assert!(pending.is_empty());
    }
}
