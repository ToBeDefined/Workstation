mod error;
mod format;

pub use error::{CliError, EXIT_CONNECT, EXIT_RPC, EXIT_USAGE, format_error};
pub use format::format_success;

#[cfg(test)]
use crate::types::RpcError;
#[cfg(test)]
use serde_json::{Value, json};
#[cfg(test)]
use std::path::Path;

#[cfg(test)]
pub(in crate::cli_output) use format::truncate;

#[cfg(test)]
mod tests;
