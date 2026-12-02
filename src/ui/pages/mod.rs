//! One module per page of the window. Each is an `impl LcscSeekToolsUi` block so the
//! pages can live in their own files while sharing the single view entity that
//! GPUI renders.

pub mod export;
pub mod history;
pub mod monitor;
pub mod settings;
pub mod symbol_settings;
pub mod web_preview;
