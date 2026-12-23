//! W1 part B's exports: threads, search, the unread divider and message links.

use crate::SemaphoreCore;
use semaphore_core::CoreError;
use semaphore_core::deep_links::AppLink;
use semaphore_core::model::{
    Conversation, DmPeerReadsView, MessageLink, PeerReadView, SearchHit, SearchResultsView,
    SearchScope, SeenByView, ThreadInfo, UnreadMarker, UserView,
};

#[uniffi::remote(Record)]
pub struct SearchResultsView {
    pub state: semaphore_core::model::LoadState,
    pub scope: SearchScope,
    pub query: String,
    pub hits: Vec<SearchHit>,
    pub more: bool,
    pub loading_more: bool,
}

#[uniffi::remote(Record)]
pub struct PeerReadView {
    pub user: UserView,
    pub last_read_at_ms: i64,
}

#[uniffi::remote(Record)]
pub struct DmPeerReadsView {
    pub state: semaphore_core::model::LoadState,
    pub dm_group_id: String,
    pub peers: Vec<PeerReadView>,
}

#[uniffi::remote(Record)]
pub struct SeenByView {
    pub message_id: String,
    pub state: semaphore_core::model::LoadState,
    pub readers: Vec<UserView>,
    pub count: u32,
    pub more: u32,
}

/// `semaphore_core::links::parse_message_link`: what a link on this server points to.
#[uniffi::export]
pub fn parse_message_link(server_url: String, link: String) -> Option<MessageLink> {
    semaphore_core::links::parse_message_link(&server_url, &link)
}

/// Where a link into the app goes (`semaphore_core::deep_links::AppLink`).
#[uniffi::remote(Enum)]
pub enum AppLink {
    Community {
        community_id: String,
    },
    Channel {
        community_id: String,
        channel_id: String,
    },
    DmInbox,
    Dm {
        dm_group_id: String,
    },
    Invite {
        invite_code: String,
    },
    ResetPassword {
        token: Option<String>,
    },
    Message {
        link: MessageLink,
        thread_parent_id: Option<String>,
    },
}

/// `semaphore_core::deep_links::parse_app_link`: a `semaphore://` link, or one of this server's
/// web links (`server_url`, none while signed out); `None` for anything else.
#[uniffi::export]
pub fn parse_app_link(server_url: Option<String>, raw: String) -> Option<AppLink> {
    semaphore_core::deep_links::parse_app_link(server_url.as_deref(), &raw)
}

/// What kind of link it is, for a log line: never its ids, invite code or token.
#[uniffi::export]
pub fn app_link_kind(link: AppLink) -> String {
    link.kind().to_owned()
}

/// `semaphore_core::deep_links::message_link_url`: the web's link to a message ("Copy link").
#[uniffi::export]
pub fn message_link_url(
    server_url: String,
    community_id: Option<String>,
    conversation: Conversation,
    message_id: String,
    thread_parent_id: Option<String>,
) -> Option<String> {
    semaphore_core::deep_links::message_link_url(
        &server_url,
        community_id.as_deref(),
        &conversation,
        &message_id,
        thread_parent_id.as_deref(),
    )
}

/// `semaphore_core::deep_links::channel_link_url`: the web's link to a channel ("Copy link").
#[uniffi::export]
pub fn channel_link_url(
    server_url: String,
    community_id: String,
    channel_id: String,
) -> Option<String> {
    semaphore_core::deep_links::channel_link_url(&server_url, &community_id, &channel_id)
}

#[uniffi::export]
impl SemaphoreCore {
    pub async fn mark_read(
        &self,
        conversation: Conversation,
        message_id: String,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.mark_read(conversation, message_id).await })
            .await
    }

    /// The community menu's "Mark all as read".
    pub async fn mark_community_read(&self, community_id: String) -> Result<(), CoreError> {
        self.run(move |core| async move { core.mark_community_read(community_id).await })
            .await
    }

    pub async fn mark_conversation_read(
        &self,
        conversation: Conversation,
    ) -> Result<bool, CoreError> {
        self.run(move |core| async move { core.mark_conversation_read(conversation).await })
            .await
    }

    pub fn thread_info(&self, parent_message_id: String) -> ThreadInfo {
        self.sync(move |core| core.thread_info(parent_message_id))
    }

    pub async fn set_thread_subscribed(
        &self,
        parent_message_id: String,
        subscribed: bool,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move {
            core.set_thread_subscribed(parent_message_id, subscribed)
                .await
        })
        .await
    }

    pub async fn search_messages(
        &self,
        scope: SearchScope,
        query: String,
        limit: Option<u32>,
    ) -> Result<Vec<SearchHit>, CoreError> {
        self.run(move |core| async move { core.search_messages(scope, query, limit).await })
            .await
    }

    /// The first page of a search, cached; read again after `ViewChanged(Search)`.
    pub fn search_results(&self, scope: SearchScope, query: String) -> SearchResultsView {
        self.sync(move |core| core.search_results(scope, query))
    }

    /// The next page of `search_results`, when it says `more`.
    pub async fn load_more_search(
        &self,
        scope: SearchScope,
        query: String,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.load_more_search(scope, query).await })
            .await
    }

    pub fn dm_peer_reads(&self, dm_group_id: String) -> DmPeerReadsView {
        self.sync(move |core| core.dm_peer_reads(dm_group_id))
    }

    pub fn seen_by(&self, conversation: Conversation, message_id: String) -> SeenByView {
        self.sync(move |core| core.seen_by(conversation, message_id))
    }

    pub fn unread_marker(&self, conversation: Conversation) -> Option<UnreadMarker> {
        self.sync(move |core| core.unread_marker(conversation))
    }

    pub fn clear_unread_marker(&self, conversation: Conversation) {
        self.sync(move |core| {
            core.clear_unread_marker(conversation);
        })
    }

    pub async fn open_message_link(
        &self,
        link: String,
        parent_message_id: Option<String>,
    ) -> Result<Conversation, CoreError> {
        self.run(move |core| async move { core.open_message_link(link, parent_message_id).await })
            .await
    }
}

#[cfg(test)]
mod tests {
    use crate::{CoreListener, SemaphoreCore, WallClock};
    use semaphore_core::CoreEvent;
    use semaphore_core::model::{LoadState, SearchScope};
    use std::sync::Arc;

    struct FixedClock;
    impl WallClock for FixedClock {
        fn now_ms(&self) -> u64 {
            1_000
        }
    }

    struct Listener;
    impl CoreListener for Listener {
        fn on_event(&self, _event: CoreEvent) {}
    }

    fn core() -> Arc<SemaphoreCore> {
        SemaphoreCore::new(Arc::new(FixedClock), Arc::new(Listener))
    }

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }

    fn channel() -> SearchScope {
        SearchScope::Channel { id: "ch-1".into() }
    }

    #[test]
    fn a_blank_query_is_ready_with_nothing_and_no_more() {
        let view = core().search_results(channel(), "   ".into());
        assert_eq!(view.state, LoadState::Ready);
        assert_eq!(view.query, "");
        assert!(view.hits.is_empty());
        assert!(!view.more);
        assert!(!view.loading_more);
    }

    #[test]
    fn a_query_is_trimmed_and_kept_with_its_scope() {
        let view = core().search_results(channel(), "  friday ".into());
        assert_eq!(view.query, "friday");
        assert_eq!(view.scope, channel());
        assert!(view.hits.is_empty(), "nothing has answered yet");
        assert!(!view.more);
    }

    #[test]
    fn more_of_a_blank_query_asks_nothing() {
        let result = block_on(core().load_more_search(channel(), " ".into()));
        assert!(result.is_ok());
    }

    #[test]
    fn more_signed_out_fails() {
        let result = block_on(core().load_more_search(channel(), "friday".into()));
        assert!(result.is_err());
    }
}
