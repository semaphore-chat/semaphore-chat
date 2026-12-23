//! W2's notification centre, settings, channel levels, badge and OS notifications.

use crate::SemaphoreCore;
use semaphore_core::CoreError;
use semaphore_core::model::{
    CallCancelReason, ChannelNotifyLevelView, FriendRequestAlert, LoadState, MessageLink,
    NotificationKind, NotificationList, NotificationRow, NotificationSettings,
    NotificationSettingsPatch, NotificationSettingsView, NotifyLevel, NotifySound, OsNotification,
    PushPayload, PushTestResult, PushedCallCancel, PushedCallRing, UserView,
};

#[uniffi::remote(Enum)]
pub enum NotificationKind {
    Mention,
    MentionEveryone,
    DirectMessage,
    ChannelMessage,
    ThreadReply,
    IncomingCall,
}

#[uniffi::remote(Record)]
pub struct NotificationRow {
    pub id: String,
    pub kind: NotificationKind,
    pub author: UserView,
    pub link: MessageLink,
    pub parent_message_id: Option<String>,
    pub channel_name: Option<String>,
    pub preview: String,
    pub created_at_ms: i64,
    pub read: bool,
}

#[uniffi::remote(Record)]
pub struct NotificationList {
    pub state: LoadState,
    pub rows: Vec<NotificationRow>,
    pub unread_count: u32,
    pub has_more: bool,
}

#[uniffi::remote(Enum)]
pub enum NotifyLevel {
    All,
    Mentions,
    Muted,
}

#[uniffi::remote(Enum)]
pub enum NotifySound {
    Default,
    Mention,
    Dm,
}

#[uniffi::remote(Record)]
pub struct NotificationSettings {
    pub desktop_enabled: bool,
    pub play_sound: bool,
    pub sound: NotifySound,
    pub dnd: bool,
    pub dnd_start: Option<String>,
    pub dnd_end: Option<String>,
    pub dnd_timezone: Option<String>,
    pub default_level: NotifyLevel,
    pub dm_notifications: bool,
    #[uniffi(default = None)]
    pub friend_requests: Option<bool>,
}

#[uniffi::remote(Record)]
pub struct NotificationSettingsPatch {
    pub desktop_enabled: Option<bool>,
    pub play_sound: Option<bool>,
    pub sound: Option<NotifySound>,
    pub dnd: Option<bool>,
    pub dnd_start: Option<String>,
    pub dnd_end: Option<String>,
    pub dnd_timezone: Option<String>,
    pub default_level: Option<NotifyLevel>,
    pub dm_notifications: Option<bool>,
    #[uniffi(default = None)]
    pub friend_requests: Option<bool>,
}

#[uniffi::remote(Record)]
pub struct NotificationSettingsView {
    pub state: LoadState,
    pub settings: NotificationSettings,
}

#[uniffi::remote(Record)]
pub struct ChannelNotifyLevelView {
    pub state: LoadState,
    pub level: Option<NotifyLevel>,
    pub effective: NotifyLevel,
}

#[uniffi::remote(Record)]
pub struct OsNotification {
    pub id: String,
    pub tag: String,
    pub kind: NotificationKind,
    pub title: String,
    pub body: String,
    pub link: MessageLink,
    pub parent_message_id: Option<String>,
    pub sound: Option<NotifySound>,
    #[uniffi(default = None)]
    pub sender: Option<UserView>,
    #[uniffi(default = None)]
    pub conversation_title: Option<String>,
    #[uniffi(default = false)]
    pub is_group: bool,
    #[uniffi(default = None)]
    pub sent_at_ms: Option<i64>,
}

#[uniffi::export]
impl SemaphoreCore {
    pub fn notifications(&self) -> NotificationList {
        self.sync(move |core| core.notifications())
    }

    pub async fn load_more_notifications(&self) -> Result<(), CoreError> {
        self.run(move |core| async move { core.load_more_notifications().await })
            .await
    }

    pub async fn mark_notification_read(&self, notification_id: String) -> Result<(), CoreError> {
        self.run(move |core| async move { core.mark_notification_read(notification_id).await })
            .await
    }

    pub async fn mark_all_notifications_read(&self) -> Result<(), CoreError> {
        self.run(move |core| async move { core.mark_all_notifications_read().await })
            .await
    }

    pub async fn dismiss_notification(&self, notification_id: String) -> Result<(), CoreError> {
        self.run(move |core| async move { core.dismiss_notification(notification_id).await })
            .await
    }

    pub fn notification_settings(&self) -> NotificationSettingsView {
        self.sync(move |core| core.notification_settings())
    }

    pub async fn update_notification_settings(
        &self,
        patch: NotificationSettingsPatch,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.update_notification_settings(patch).await })
            .await
    }

    pub fn channel_notify_level(&self, channel_id: String) -> ChannelNotifyLevelView {
        self.sync(move |core| core.channel_notify_level(channel_id))
    }

    pub fn channel_notify_level_known(&self, channel_id: String) -> Option<ChannelNotifyLevelView> {
        self.sync(move |core| core.channel_notify_level_known(channel_id))
    }

    pub async fn load_channel_levels(&self, community_id: String) {
        self.run(move |core| async move { core.load_channel_levels(community_id).await })
            .await
    }

    pub async fn set_channel_notify_level(
        &self,
        channel_id: String,
        level: Option<NotifyLevel>,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.set_channel_notify_level(channel_id, level).await })
            .await
    }

    pub fn badge_count(&self) -> u32 {
        self.sync(move |core| core.badge_count())
    }

    /// The instance's VAPID public key, or `None` when push is not configured. Works while
    /// suspended: REST does not need the socket.
    pub async fn push_vapid_key(&self) -> Result<Option<String>, CoreError> {
        self.run(move |core| async move { core.push_vapid_key().await })
            .await
    }

    /// Registers a UnifiedPush distributor's Web Push subscription.
    pub async fn push_subscribe(
        &self,
        endpoint: String,
        p256dh: String,
        auth: String,
        user_agent: Option<String>,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move {
            core.push_subscribe(endpoint, p256dh, auth, user_agent)
                .await
        })
        .await
    }

    /// Sends a test push to every one of the user's subscriptions (`POST /api/push/test`).
    /// `sent == 0`: the server has no subscription for this user.
    pub async fn push_test(&self) -> Result<PushTestResult, CoreError> {
        self.run(move |core| async move { core.push_test().await })
            .await
    }

    /// Forgets a push subscription.
    pub async fn push_unsubscribe(&self, endpoint: String) -> Result<(), CoreError> {
        self.run(move |core| async move { core.push_unsubscribe(endpoint).await })
            .await
    }
}

/// An OS notification from the bytes a UnifiedPush connector decrypted (`aes128gcm`, RFC 8291),
/// or `None` when they are not a payload this build understands. Needs no core instance: the
/// connector runs in its own process, before the app has started one.
#[uniffi::export]
pub fn from_push_payload(bytes: Vec<u8>) -> Option<OsNotification> {
    semaphore_core::notify::from_push_payload(&bytes)
}

#[uniffi::remote(Record)]
pub struct PushedCallRing {
    pub dm_group_id: String,
    pub caller_id: String,
    pub caller_name: String,
    pub is_group: bool,
    pub started_at_ms: u64,
    pub expires_at_ms: u64,
    pub decline_token: Option<String>,
}

#[uniffi::remote(Enum)]
pub enum CallCancelReason {
    Ended,
    Declined,
    Answered,
    Other,
}

#[uniffi::remote(Record)]
pub struct PushedCallCancel {
    pub dm_group_id: String,
    pub reason: CallCancelReason,
    pub caller_name: String,
    pub started_at_ms: Option<u64>,
}

#[uniffi::remote(Enum)]
pub enum PushPayload {
    Message {
        notification: OsNotification,
    },
    CallRing {
        ring: PushedCallRing,
    },
    CallCancel {
        cancel: PushedCallCancel,
    },
    Test {
        title: String,
        body: String,
    },
    Read {
        tag: Option<String>,
        read_up_to_ms: Option<i64>,
    },
    FriendRequest {
        request: FriendRequestAlert,
    },
    FriendRequestWithdrawn {
        friendship_id: String,
        tag: String,
    },
}

#[uniffi::remote(Record)]
pub struct FriendRequestAlert {
    pub friendship_id: String,
    pub tag: String,
    pub title: String,
    pub body: String,
    pub sender: UserView,
    pub sent_at_ms: i64,
}

#[uniffi::remote(Record)]
pub struct PushTestResult {
    pub sent: u32,
    pub failed: u32,
}

/// What the bytes a UnifiedPush connector decrypted are: a message notification, a DM call's ring
/// or its cancel, or `None` for anything this build doesn't understand (`notify::parse_push`).
/// Needs no core instance, like [`from_push_payload`].
#[uniffi::export]
pub fn parse_push(bytes: Vec<u8>) -> Option<PushPayload> {
    semaphore_core::notify::parse_push(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decrypted_payload_becomes_the_exported_notification_without_a_core() {
        let payload = br#"{
            "title": "Ada",
            "body": "the message",
            "tag": "ignored",
            "data": {
                "notificationId": "00000000-0000-4000-8000-0000000000f1",
                "channelId": null,
                "communityId": null,
                "directMessageGroupId": "00000000-0000-4000-8000-0000000000d7",
                "type": "DIRECT_MESSAGE",
                "markReadToken": "token",
                "messageId": "00000000-0000-4000-8000-0000000000f2",
                "parentMessageId": null
            }
        }"#;
        let notification = from_push_payload(payload.to_vec()).expect("a push payload");
        assert_eq!(notification.kind, NotificationKind::DirectMessage);
        assert_eq!(notification.tag, "dm:00000000-0000-4000-8000-0000000000d7");
        assert_eq!(notification.title, "Ada");
        assert_eq!(notification.body, "the message");
        assert_eq!(
            notification.link.message_id.as_deref(),
            Some("00000000-0000-4000-8000-0000000000f2")
        );
        assert!(from_push_payload(b"not a payload".to_vec()).is_none());
    }

    #[test]
    fn a_read_push_crosses_the_ffi_with_its_tag() {
        let payload = br#"{"title":"","body":"","data":{"type":"NOTIFICATIONS_READ","v":1,"scope":"channel","channelId":"c1","readUpTo":5}}"#;
        assert_eq!(
            parse_push(payload.to_vec()),
            Some(PushPayload::Read {
                tag: Some("channel:c1".into()),
                read_up_to_ms: Some(5),
            })
        );
        let all = br#"{"data":{"type":"NOTIFICATIONS_READ","v":1,"scope":"all"}}"#;
        assert_eq!(
            parse_push(all.to_vec()),
            Some(PushPayload::Read {
                tag: None,
                read_up_to_ms: None
            })
        );
    }

    #[test]
    fn friend_request_pushes_cross_the_ffi() {
        const ID: &str = "00000000-0000-4000-8000-0000000000f7";
        let request = format!(
            r#"{{"title":"x","body":"y","data":{{"type":"FRIEND_REQUEST","v":1,"friendshipId":"{ID}","senderId":"{ID}","senderName":"Ada","sentAt":5}}}}"#
        );
        let Some(PushPayload::FriendRequest { request }) = parse_push(request.into_bytes()) else {
            panic!("a friend request push");
        };
        assert_eq!(request.title, "Ada");
        assert_eq!(request.tag, format!("friend-request:{ID}"));
        assert_eq!(request.sent_at_ms, 5);
        let withdrawn = format!(
            r#"{{"data":{{"type":"FRIEND_REQUEST_WITHDRAWN","v":1,"friendshipId":"{ID}"}}}}"#
        );
        assert_eq!(
            parse_push(withdrawn.into_bytes()),
            Some(PushPayload::FriendRequestWithdrawn {
                friendship_id: ID.into(),
                tag: format!("friend-request:{ID}"),
            })
        );
    }
}
