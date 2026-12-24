//! Ponte de mídia Android <-> MPRIS (root primeiro, API do app como plano B).
pub mod backend;
pub mod media;

pub use backend::{Result, Via};
