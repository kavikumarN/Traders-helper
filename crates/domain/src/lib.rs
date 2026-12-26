//! Trading rules and account limits. Pure logic: no I/O, no clock.
//!
//! Money and prices are integers in paise. Times are IST wall-clock times.

mod exits;
mod limits;
mod market;
mod model;
mod options;
mod report;
mod review;
mod signal;
mod smc;
mod study;
mod trail;
mod validate;

pub use exits::*;
pub use limits::*;
pub use market::*;
pub use model::*;
pub use options::*;
pub use report::*;
pub use review::*;
pub use signal::*;
pub use smc::*;
pub use study::*;
pub use trail::*;
pub use validate::*;
