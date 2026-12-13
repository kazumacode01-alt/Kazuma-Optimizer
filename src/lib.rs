//! Kazuma Optimizer: ядро, каталог твиков и интерфейс.
//!
//! Правило проекта: система меняется только функциями модуля `engine`.

pub mod catalog;
pub mod engine;
pub mod smbios;
pub mod sys;
pub mod vdf;

pub use sys::process_running;
