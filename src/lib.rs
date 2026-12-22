//! Kazuma Optimizer: ядро, каталог твиков и интерфейс.
//!
//! Правило проекта: система меняется только функциями модуля `engine`.

pub mod catalog;
pub mod engine;
pub mod health;
pub mod icon;
pub mod pnp;
pub mod smbios;
pub mod sys;
pub mod tools;
pub mod ui;
pub mod vdf;

pub use sys::{elevated, process_running};
