//! OpenWorkplace's web client (`docs/design.md`, "Web client"): sign in, add this
//! browser as a device, read sealed mail, and write and send it. It calls the API of
//! `docs/web-api.md`, decrypts with Kith's vault in the browser and shows a message only
//! as the sanitizer wrote it, in a frame that runs nothing and loads nothing. The one
//! JavaScript island is the PDF preview (`pdf/frame.js`, PDF.js, in a sandboxed frame).
//!
//! What decides something is in modules that need no browser, so it is tested natively:
//! [`api`] (what the server says), [`device`] (this browser's keys and what they sign),
//! [`mail`] (opening and showing a message), [`compose`] (writing an RFC 5322 message),
//! [`draft`] (replies, forwards and their quotations), [`drafts`] (saved drafts), [`delivery`] (what became of a
//! sent message), [`team`] (shared mailboxes and sending for others) and [`keys`]
//! (keyboard shortcuts). The user interface exists only on `wasm32`.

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
pub mod compose;
pub mod delivery;
pub mod device;
pub mod draft;
pub mod drafts;
pub mod files;
pub mod keys;
pub mod mail;
pub mod preview;
pub mod team;

#[cfg(target_arch = "wasm32")]
mod app;
