//! Frontend-free core for `apic`: the contract model and the parse, validate,
//! load/save, template, and Postman, OpenAPI and Bruno import and Postman export logic shared by the CLI and
//! future frontends.

mod bruno;
pub mod config;
pub mod convert;
pub mod converter;
pub mod edit;
pub mod env;
pub mod export;
pub mod file;
pub mod fuzzy;
pub mod grpc;
pub mod http;
pub mod json;
mod openapi;
pub mod template;
pub mod url;
pub mod validate;
pub mod vars;
pub mod ws;

pub use validate::validate_dir;
