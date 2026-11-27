//! OpenWorkplace's web client (`docs/design.md`, "Second slice (M1b)"): sign in, add
//! this browser as a device, and read sealed mail. It calls the API of
//! `docs/web-api.md`, decrypts with Kith's vault in the browser and shows a message only
//! as the sanitizer wrote it, in a frame that runs nothing and loads nothing.
//!
//! What decides something is in modules that need no browser, so it is tested natively:
//! [`api`] (what the server says), [`device`] (this browser's keys and what they sign)
//! and [`mail`] (opening and showing a message). The user interface exists only on
//! `wasm32`.

#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic
    )
)]

pub mod api;
pub mod device;
pub mod mail;

#[cfg(target_arch = "wasm32")]
mod app;
