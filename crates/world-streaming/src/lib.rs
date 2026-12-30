//! Асинхронная загрузка чанков вокруг одного якоря без привязки к камере и отрисовке.
//!
//! Подключите [`ChunkStreamingPlugin`], добавьте мир в [`LoadedWorlds`] и задайте
//! область через [`ChunkLoadAnchor`]. Плагин публикует изменения в [`ChunkChanges`].

mod load_anchor;
mod loading;
mod plugin;

pub use load_anchor::ChunkLoadAnchor;
pub use loading::{ChunkChanges, ChunkLoadQueue};
pub use plugin::{ChunkStreamingPlugin, ChunkStreamingSystems, LoadedWorlds};
