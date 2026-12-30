//! Асинхронная загрузка чанков вокруг одного якоря без привязки к камере и отрисовке.

mod load_anchor;
mod loading;

pub use load_anchor::ChunkLoadAnchor;
pub use loading::{ChunkChanges, ChunkLoadQueue};
