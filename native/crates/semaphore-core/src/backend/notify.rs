//! The notification centre, notification settings and per-channel levels. The unread count is in
//! [`CommunitiesBackend`](super::CommunitiesBackend), where the rail first needed it.

use async_trait::async_trait;
use semaphore_wire::types as wire;

use super::{BackendResult, unsupported};

/// Part of [`Backend`](super::Backend). Defaults until a backend has them.
#[async_trait]
pub trait NotifyBackend: Send + Sync {
    /// Pass `unread_only` only as `Some(true)`: the server reads any value, `false` included, as
    /// true. Its `total` is the size of the page sent, not of the list.
    async fn notifications_controller_get_notifications(
        &self,
        _limit: Option<u64>,
        _offset: Option<u64>,
        _unread_only: Option<bool>,
    ) -> BackendResult<wire::NotificationListResponseDto> {
        Err(unsupported("listing notifications"))
    }
    async fn notifications_controller_mark_as_read(
        &self,
        _id: String,
    ) -> BackendResult<wire::NotificationDto> {
        Err(unsupported("marking notifications read"))
    }
    async fn notifications_controller_mark_all_as_read(
        &self,
    ) -> BackendResult<wire::UnreadCountResponseDto> {
        Err(unsupported("marking notifications read"))
    }
    async fn notifications_controller_dismiss_notification(
        &self,
        _id: String,
    ) -> BackendResult<wire::NotificationDto> {
        Err(unsupported("dismissing notifications"))
    }
    async fn notifications_controller_get_settings(
        &self,
    ) -> BackendResult<wire::UserNotificationSettingsDto> {
        Err(unsupported("reading notification settings"))
    }
    /// `body` is an `UpdateNotificationSettingsDto` as JSON, because clearing a DND time needs an
    /// explicit `null`, which the generated type can't send.
    async fn notifications_controller_update_settings(
        &self,
        _body: serde_json::Value,
    ) -> BackendResult<wire::UserNotificationSettingsDto> {
        Err(unsupported("saving notification settings"))
    }
    /// `None`: the channel has no level of its own. The server answers that with an empty body.
    async fn notifications_controller_get_channel_override(
        &self,
        _channel_id: String,
    ) -> BackendResult<Option<wire::ChannelNotificationOverrideDto>> {
        Err(unsupported("reading channel notification levels"))
    }
    /// `GET /api/notifications/channel-overrides`: every channel level of this user's own, in
    /// channels they can see. A server older than it answers 404 for the route.
    async fn notifications_controller_get_channel_overrides(
        &self,
    ) -> BackendResult<Vec<wire::ChannelNotificationOverrideDto>> {
        Err(unsupported("reading channel notification levels"))
    }
    async fn notifications_controller_set_channel_override(
        &self,
        _channel_id: String,
        _body: wire::UpdateChannelOverrideDto,
    ) -> BackendResult<wire::ChannelNotificationOverrideDto> {
        Err(unsupported("setting channel notification levels"))
    }
    async fn notifications_controller_delete_channel_override(
        &self,
        _channel_id: String,
    ) -> BackendResult<()> {
        Err(unsupported("clearing channel notification levels"))
    }
    /// `GET /api/push/vapid-public-key`: `public_key` is `None` when the instance has no push
    /// configured.
    async fn push_notifications_controller_get_vapid_public_key(
        &self,
    ) -> BackendResult<wire::VapidPublicKeyResponseDto> {
        Err(unsupported("reading the push key"))
    }
    /// `POST /api/push/subscribe`: the device's Web Push subscription.
    async fn push_notifications_controller_subscribe(
        &self,
        _body: wire::SubscribePushDto,
    ) -> BackendResult<wire::SuccessMessageDto> {
        Err(unsupported("subscribing to push"))
    }
    /// `DELETE /api/push/unsubscribe`.
    async fn push_notifications_controller_unsubscribe(
        &self,
        _body: wire::UnsubscribePushDto,
    ) -> BackendResult<wire::SuccessMessageDto> {
        Err(unsupported("unsubscribing from push"))
    }
    /// `POST /api/push/test`: a test push to every one of the user's subscriptions. `sent` is 0
    /// when the user has none; a 404 means the instance has no push configured.
    async fn push_notifications_controller_send_test_push_to_self(
        &self,
    ) -> BackendResult<wire::TestPushResponseDto> {
        Err(unsupported("sending a test push"))
    }
}
