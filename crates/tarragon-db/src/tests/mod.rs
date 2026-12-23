//! Tests for the schema, repositories, filter engine, and settings.
//!
//! Every test uses a temporary database file. WAL needs a file, so the tests
//! do not use an in-memory database.

mod auto_colored;
mod batch;
mod favorites;
mod filter;
mod filter_folder;
mod folder;
mod folder_listing;
mod library;
mod pragmas;
mod relocate;
mod rename;
mod repository;
mod roots;
mod settings;
mod settings_repair;
mod support;
mod tag_rename;
mod thumbnail_order;
mod window_state;
