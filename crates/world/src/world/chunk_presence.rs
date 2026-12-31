use crate::ChunkPos;
use foldhash::HashMap;

const EDGE: i32 = u64::BITS as i32;

/// Страница покрывает 64 × 64 чанка в плоскости XZ на одной высоте Y.
struct Page {
    rows: [u64; EDGE as usize],
    // Бит Z установлен, пока в строке есть хотя бы один загруженный чанк.
    active_rows: u64,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            rows: [0; EDGE as usize],
            active_rows: 0,
        }
    }
}

/// Разреженный индекс загруженных чанков одного мира.
#[derive(Default)]
pub(super) struct ChunkPresence {
    pages: HashMap<(i32, i32, i32), Box<Page>>,
}

impl ChunkPresence {
    pub(super) fn loaded_x_mask(&self, pos: ChunkPos) -> u64 {
        let (key, row, _) = split(pos);
        self.pages.get(&key).map_or(0, |page| page.rows[row])
    }

    pub(super) fn insert(&mut self, pos: ChunkPos) {
        let (key, row, bit) = split(pos);
        let page = self.pages.entry(key).or_default();
        page.rows[row] |= bit;
        page.active_rows |= 1 << row;
    }

    pub(super) fn remove(&mut self, pos: ChunkPos) {
        let (key, row, bit) = split(pos);
        let page = self
            .pages
            .get_mut(&key)
            .expect("Missing page for a loaded chunk");
        page.rows[row] &= !bit;
        if page.rows[row] == 0 {
            page.active_rows &= !(1 << row);
            if page.active_rows == 0 {
                self.pages.remove(&key);
            }
        }
    }
}

/// Ключ страницы (X, Y, Z), номер строки по Z и бит чанка по X.
fn split(pos: ChunkPos) -> ((i32, i32, i32), usize, u64) {
    let key = (pos.x().div_euclid(EDGE), pos.y(), pos.z().div_euclid(EDGE));
    let row = pos.z().rem_euclid(EDGE) as usize;
    let bit = 1 << pos.x().rem_euclid(EDGE);
    (key, row, bit)
}

#[cfg(test)]
mod tests {
    use super::ChunkPresence;
    use crate::ChunkPos;

    #[test]
    fn page_is_released_only_after_its_last_chunk_is_removed() {
        let first = ChunkPos::new(-64, 7, -64).unwrap();
        let last = ChunkPos::new(-1, 7, -64).unwrap();
        let other_row = ChunkPos::new(-64, 7, -1).unwrap();
        let mut index = ChunkPresence::default();
        for pos in [first, last, other_row] {
            index.insert(pos);
        }
        assert_eq!(index.pages.len(), 1);
        index.remove(first);
        index.remove(other_row);
        assert_eq!(index.loaded_x_mask(first), 1 << 63);
        index.remove(last);
        assert!(index.pages.is_empty());
    }
}
