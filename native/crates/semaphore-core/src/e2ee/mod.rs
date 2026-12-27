//! End-to-end encryption on a device.
//!
//! - [`account`]: what is stored for one account, what is done at opening, and in which order it
//!   is written. No input or output: it takes what was read and says what to write.
//! - [`store`]: the two places it is stored (the platform's secret store for the private keys, a
//!   file for everything else), and the driver that does what [`account`] says.

pub mod account;
pub mod store;
