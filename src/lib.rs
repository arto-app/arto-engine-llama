//! An Arto extension that runs GGUF models with llama.cpp.
//!
//! - [`protocol`]: what Arto and the engine say to each other.
//! - [`inference`]: the model, loaded once and answering several texts at a
//!   time.
//! - [`server`]: the engine's side of the session.
//! - [`client`]: Arto's side, which the measuring client uses.

pub mod client;
pub mod inference;
pub mod protocol;
pub mod server;
#[cfg(all(feature = "vulkan", any(target_os = "linux", target_os = "windows")))]
pub mod vulkan;
