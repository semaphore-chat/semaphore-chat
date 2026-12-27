//! What the dock and "All" show while the app has two or more servers (#1575): the owner puts
//! the servers together (`semaphore_core::servers::merge`) and each server's shell draws it.

use super::lounge::{DockPin, DockRest, SheetGroup};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ServersView {
    /// The dock's pins, in their order.
    pub pins: Vec<DockPin>,
    pub rest: DockRest,
    /// Every server's unread together, on the dock's Inbox.
    pub inbox_count: u32,
    /// "All", one group per server.
    pub groups: Vec<SheetGroup>,
}
