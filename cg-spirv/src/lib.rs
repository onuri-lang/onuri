//! Onuri SPIR-V backend (ADR-0025 decision 3): a SPIR-V binary module writer and the lowering
//! of `handler(kernel)` functions to Vulkan compute shaders. Standard library only; no shader
//! compiler or SPIR-V library is linked (CONSTITUTION 2.1, 2.3). `spirv-val` and the Vulkan
//! drivers are test oracles only (CONSTITUTION 2.5).

pub mod cfg;
pub mod lower;
pub mod spirv;
pub mod uniform;

pub use lower::{Options, UNSUPPORTED, lower};
