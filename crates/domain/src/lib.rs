//! Trading rules and account limits. Pure logic: no I/O, no clock.
//!
//! Money and prices are integers in paise. Times are IST wall-clock times.

mod limits;
mod market;
mod model;
mod review;
mod signal;
mod study;
mod trail;
mod validate;

pub use limits::*;
pub use market::*;
pub use model::*;
pub use review::*;
pub use signal::*;
pub use study::*;
pub use trail::*;
pub use validate::*;
