/// Возвращает индексы установленных битов по возрастанию, от 0 до 63.
/// Младший бит имеет индекс 0. Для нулевой маски итератор пуст.
pub fn iter_set_bits(mut bits: u64) -> impl Iterator<Item = u8> {
    std::iter::from_fn(move || {
        let index = bits.lowest_one()? as u8;
        // Сбрасываем только младший установленный бит.
        bits &= bits - 1;
        Some(index)
    })
}
