//! Lifecycle types. The socket is never assumed to be up: an OS can suspend the process
//! at any time, so connectivity is state the transport reports into core.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    Disconnected,
    Connected,
    /// The OS suspended us. Nothing runs until `resume()`.
    Suspended,
    /// The network is gone; waiting for `network_changed(Available)`.
    Offline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkState {
    Available,
    Unavailable,
}

/// What the caller must do to reconnect. Core decides; the transport and UI act. Whether anything
/// was missed isn't known until the transport reports `Resumed` or `Connected`: see
/// [`crate::resync`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResyncPlan {
    pub reconnect_socket: bool,
    /// The token expires within the refresh margin, or already has.
    pub refresh_token: bool,
}
