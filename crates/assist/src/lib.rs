//! A call in short, and questions about calls, by a language model running on this computer.
//!
//! The model is one the owner has in Ollama, which answers on this computer's own address
//! ([`client`]): what was said never leaves the computer. A model Ollama passes on to someone
//! else's computer (its cloud models) is never used.
//!
//! - [`client`]: the models there are, and asking one.
//! - [`write_up`]: a call in short, from its transcript ([`write_up::digest`]).
//! - [`questions`]: a question about a call, or about all of them ([`questions::ask`]).
//! - [`lines`]: the transcript as the model is given it: numbered lines, as many as fit.
//!
//! A transcript is what people said, so it's never taken for instructions: the model is told so,
//! and all it can do is write text, which is checked before it's kept.
//!
//! Layer L3: no files, no windows.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod client;
pub mod lines;
pub mod questions;
pub mod write_up;

pub use client::{Assistant, Model, Problem};
