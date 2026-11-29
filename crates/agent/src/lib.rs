//! FluidCraft for agents: a headless [`Session`] (the editor and the simulation without a
//! window), the [`tools`] agents call, and an [`mcp`] server speaking the Model Context
//! Protocol over stdio. Every edit is a `fluidcraft_model::Command`, as in the editor.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]
#![forbid(unsafe_code)]

#[cfg(not(target_arch = "wasm32"))]
pub mod acp;
#[cfg(not(target_arch = "wasm32"))]
pub mod api;
pub mod assistant;
#[cfg(not(target_arch = "wasm32"))]
pub mod live;
pub mod mcp;
pub mod session;
pub mod tools;

pub use mcp::Server;
pub use session::Session;

#[cfg(test)]
mod tests;
