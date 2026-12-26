// Generated from semaphore-core's moderation.rs, channel_presets.rs, wording.rs and model/themes.rs. Don't edit:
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
    const val DARK_THEMES = "Dark themes"
    const val LIGHT_THEMES = "Light themes"
    const val THEMES_DESCRIPTION = "Pick a theme for dark and one for light. Changes apply as you go."
    const val THEME_CUSTOM = "Custom"
    const val THEME_CUSTOM_LINE = "Your own colors."
    const val USED_WHEN_DARK = "Used when your device is dark."
    const val USED_WHEN_LIGHT = "Used when your device is light."
    const val BACKGROUND = "Background"
    const val ACCENT = "Accent"
    const val ANY_COLOR = "Any color works: the app keeps text readable on it."
    const val STRENGTH = "Strength"
    const val SHADE = "Shade"
    const val START_FROM_THEME = "Start from this theme"
    const val RESET = "Reset"
    const val THEME_SAVE_FAILED = "Your change wasn't saved."
    const val THEMES_LOAD_FAILED = "Couldn't load your themes."
    const val WITHOUT_FRAME = "Your copy comes without the colored frame."
    const val WITHOUT_CONTRAST = "Your copy comes without the outlines and the stronger text."
    const val WITHOUT_FRAME_AND_CONTRAST = "Your copy comes without the colored frame, the outlines and the stronger text."
    const val MADE_LIGHTER = "Made lighter so it stands out."
    const val MADE_DARKER = "Made darker so it stands out."
}
