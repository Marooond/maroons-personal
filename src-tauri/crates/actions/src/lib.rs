//! Every side-effecting operation goes through this crate.
//!
//! The destructive-action contract: the UI asks to *prepare* an action, the
//! backend validates it and returns a preview plus a single-use confirmation
//! token; only redeeming that token (after the user confirms in the dialog)
//! executes it. Targets are re-verified at execution (PID + creation time,
//! protection rules) and every execution is logged by the caller.

pub mod token;
#[cfg(windows)]
pub mod process;
#[cfg(windows)]
pub mod power;
#[cfg(windows)]
pub mod shell;
#[cfg(windows)]
pub mod paths;
#[cfg(windows)]
pub mod safetynet;
#[cfg(windows)]
pub mod files;
#[cfg(windows)]
pub mod cleanup;
#[cfg(windows)]
pub mod netdiag;
#[cfg(windows)]
pub mod appctl;
pub mod gpu_pref;
#[cfg(windows)]
pub mod perf;

pub use token::{Action, Issued, Tokens};
