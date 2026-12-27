use foldhash::{HashMap, HashMapExt};
use std::num::NonZeroU16;
use thiserror::Error;

/// Номер типа блока в конкретном [`BlockRegistry`].
///
/// Номера начинаются с единицы. Ноль свободен для `None`, поэтому
/// `BlockTypeId` и `Option<BlockTypeId>` занимают по два байта.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockTypeId(NonZeroU16);

impl BlockTypeId {
    fn index(self) -> usize {
        usize::from(self.0.get() - 1)
    }
}

/// Общее описание всех блоков одного типа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockType {
    /// Постоянный ключ для сопоставления типов между реестрами, например `vs:stone`.
    pub key: &'static str,
}

/// Ошибка создания реестра типов блоков.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum BlockRegistryError {
    /// У определения с указанным индексом во входном списке пустой ключ.
    #[error("Block type at index {index} has an empty key")]
    EmptyKey { index: usize },

    /// Этот ключ уже встречался во входном списке.
    #[error("Duplicate block type key {0:?}")]
    DuplicateKey(&'static str),

    /// Число определений превышает 65 535.
    #[error("Received {count} block types, maximum is {max}", max = u16::MAX)]
    TooManyTypes { count: usize },
}

/// Неизменяемый реестр типов блоков. Порядок определений задаёт их числовые ID.
///
/// ```
/// use vs_world::{BlockRegistry, BlockType};
///
/// let registry = BlockRegistry::new(vec![
///     BlockType { key: "vs:stone" },
///     BlockType { key: "vs:dirt" },
/// ])?;
/// let stone = registry.id("vs:stone").unwrap();
/// assert_eq!(registry.get(stone).unwrap().key, "vs:stone");
/// # Ok::<(), vs_world::BlockRegistryError>(())
/// ```
#[derive(Debug)]
pub struct BlockRegistry {
    types: Vec<BlockType>,
    ids: HashMap<&'static str, BlockTypeId>,
}

impl BlockRegistry {
    /// Принимает до 65 535 определений с уникальными непустыми ключами.
    pub fn new(types: Vec<BlockType>) -> Result<Self, BlockRegistryError> {
        let count = types.len();
        if count > usize::from(u16::MAX) {
            return Err(BlockRegistryError::TooManyTypes { count });
        }

        let mut ids = HashMap::with_capacity(count);
        let available_ids = (NonZeroU16::MIN..=NonZeroU16::MAX).map(BlockTypeId);
        for (block, id) in types.iter().zip(available_ids) {
            if block.key.is_empty() {
                return Err(BlockRegistryError::EmptyKey { index: id.index() });
            }
            if ids.insert(block.key, id).is_some() {
                return Err(BlockRegistryError::DuplicateKey(block.key));
            }
        }

        Ok(Self { types, ids })
    }

    /// Ищет ID по точному совпадению ключа с учётом регистра.
    pub fn id(&self, key: &str) -> Option<BlockTypeId> {
        self.ids.get(key).copied()
    }

    /// Возвращает описание по номеру или `None`, если номер выходит за границы реестра.
    /// В другом реестре тот же номер может обозначать другой тип блока.
    pub fn get(&self, id: BlockTypeId) -> Option<&BlockType> {
        self.types.get(id.index())
    }
}

#[cfg(test)]
mod tests {
    use super::{BlockRegistry, BlockRegistryError, BlockType, BlockTypeId};
    use std::sync::LazyLock;

    const STONE: BlockType = BlockType { key: "vs:stone" };
    const DIRT: BlockType = BlockType { key: "vs:dirt" };
    const WOOD: BlockType = BlockType { key: "vs:wood" };

    #[test]
    fn id_and_optional_id_fit_in_two_bytes() {
        assert_eq!(size_of::<BlockTypeId>(), 2);
        assert_eq!(size_of::<Option<BlockTypeId>>(), 2);
    }

    #[test]
    fn ids_follow_input_order_across_independent_registries() {
        let types = vec![STONE, DIRT, WOOD];
        let first = BlockRegistry::new(types.clone()).unwrap();
        let second = BlockRegistry::new(types.clone()).unwrap();
        for (number, block) in (1..).zip(&types) {
            let id = first.id(block.key).unwrap();
            assert_eq!(id.0.get(), number);
            assert_eq!(first.get(id), Some(block));
            assert_eq!(second.id(block.key), Some(id));
        }

        let reordered = BlockRegistry::new(vec![DIRT, STONE, WOOD]).unwrap();
        assert_eq!(reordered.id(DIRT.key), first.id(STONE.key));
        assert_ne!(reordered.id(STONE.key), first.id(STONE.key));
    }

    #[test]
    fn unknown_keys_and_out_of_range_ids_return_none() {
        let empty = BlockRegistry::new(vec![]).unwrap();
        let registry = BlockRegistry::new(vec![STONE, DIRT]).unwrap();
        let stone = registry.id(STONE.key).unwrap();
        assert_eq!(empty.id(STONE.key), None);
        assert_eq!(empty.get(stone), None);
        assert_eq!(registry.id(WOOD.key), None);
        assert_eq!(registry.id("vs:STONE"), None);

        let larger = BlockRegistry::new(vec![STONE, DIRT, WOOD]).unwrap();
        assert_eq!(registry.get(larger.id(WOOD.key).unwrap()), None);
    }

    #[test]
    fn rejects_empty_and_duplicate_keys() {
        assert_eq!(
            BlockRegistry::new(vec![STONE, BlockType { key: "" }]).unwrap_err(),
            BlockRegistryError::EmptyKey { index: 1 },
        );
        assert_eq!(
            BlockRegistry::new(vec![STONE, DIRT, STONE]).unwrap_err(),
            BlockRegistryError::DuplicateKey(STONE.key),
        );
    }

    #[test]
    fn registry_error_messages() {
        assert_eq!(
            BlockRegistryError::EmptyKey { index: 1 }.to_string(),
            "Block type at index 1 has an empty key",
        );
        assert_eq!(
            BlockRegistryError::DuplicateKey(STONE.key).to_string(),
            r#"Duplicate block type key "vs:stone""#,
        );
        assert_eq!(
            BlockRegistryError::TooManyTypes { count: 65_536 }.to_string(),
            "Received 65536 block types, maximum is 65535",
        );
    }

    #[test]
    fn accepts_all_nonzero_ids_and_rejects_one_more_type() {
        // Определения ссылаются на статические строки, как и встроенные типы блоков.
        static KEYS: LazyLock<Vec<String>> =
            LazyLock::new(|| (1..=u16::MAX).map(|n| format!("test:{n}")).collect());
        let mut types: Vec<_> = KEYS.iter().map(|key| BlockType { key }).collect();
        let registry = BlockRegistry::new(types.clone()).unwrap();
        let last = registry.id("test:65535").unwrap();
        assert_eq!(last.0.get(), u16::MAX);
        assert_eq!(registry.get(last), types.last());

        types.push(STONE);
        assert_eq!(
            BlockRegistry::new(types).unwrap_err(),
            BlockRegistryError::TooManyTypes { count: 65_536 },
        );
    }
}
