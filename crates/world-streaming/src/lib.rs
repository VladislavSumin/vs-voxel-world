//! Асинхронная загрузка чанков вокруг одного якоря без привязки к камере и отрисовке.
//!
//! В приложении Bevy подключите [`ChunkStreamingPlugin`]. Для самостоятельного
//! управления загрузкой вызывайте [`ChunkLoadQueue::update`] напрямую.

mod load_anchor;
mod loading;
mod plugin;

pub use load_anchor::ChunkLoadAnchor;
pub use loading::{ChunkChanges, ChunkLoadQueue};
pub use plugin::{ChunkStreamingPlugin, ChunkStreamingSystems, LoadedWorlds};
