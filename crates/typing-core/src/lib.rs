//! Deterministic typing domain; callers supply time, persistence and terminal IO.
mod content;
mod engine;
mod learning;
mod model;
pub use content::*;
pub use engine::*;
pub use learning::*;
pub use model::*;
use unicode_segmentation::UnicodeSegmentation;
pub fn graphemes(text: &str) -> Vec<String> {
    text.graphemes(true).map(str::to_owned).collect()
}
