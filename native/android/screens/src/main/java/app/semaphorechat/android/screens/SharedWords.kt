// Generated from semaphore-core's moderation.rs, channel_presets.rs and wording.rs. Don't edit:
// change those, then run `SEMAPHORE_WRITE_WORDS=1 cargo test -p semaphore-core --test shared_words`.
package app.semaphorechat.android.screens

internal object SharedWords {
    const val BLOCKED_RANK = "They rank the same as or above you"
    const val BLOCKED_SELF = "You can't moderate yourself"
    const val BLOCKED_MISSING = "You don't have permission"
    const val REASON_MAX = 512
    const val BAN_DEFAULT_SECONDS = 86400
    const val TIMEOUT_DEFAULT_SECONDS = 600
    const val VIEW_LABEL = "View channel"
    const val VIEW_DESCRIPTION = "See the channel and everything in it."
    const val YOU_SUFFIX = " (you)"
    const val LOG_BAN = "Ban User"
    const val LOG_UNBAN = "Unban User"
    const val LOG_KICK = "Kick User"
    const val LOG_TIMEOUT = "Timeout User"
    const val LOG_REMOVE_TIMEOUT = "Remove Timeout"
    const val LOG_DELETE_MESSAGE = "Delete Message"
    const val LOG_PIN_MESSAGE = "Pin Message"
    const val LOG_UNPIN_MESSAGE = "Unpin Message"
    const val LOG_UNKNOWN = "Other Action"
}
