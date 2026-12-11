//! The Oxleaf starter kit: a Laravel Rust app with Oxleaf and an Inertia Vue site.

pub mod app;
pub mod config;
pub mod content;
pub mod http;
pub mod models;
pub mod oxleaf;
pub mod routes;
pub mod seed;
pub mod testing;

pub use app::{configure, create};
