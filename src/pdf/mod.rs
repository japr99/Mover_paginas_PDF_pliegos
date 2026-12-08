pub mod mover;
pub mod parse;

pub use mover::{calcular_orden, move_pages, output_path_for, validar};
pub use parse::load_document;
