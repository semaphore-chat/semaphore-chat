// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.stories.ALL_STORY_SIZES
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.kit.voice.CallBar

private val none: () -> Unit = {}

/**
 * The Lounge's frame at every size (design/guide/layouts.md "Three islands"): the list beside the
 * conversation at foldable, tablet and tablet-landscape sizes, one pane on a phone (so the phone
 * renders double as the check that a phone shows what its own screens show), the call bar under
 * the list, and the community home for a community with no channel open.
 */
val WIDE_STORIES: List<Story> = listOf(
    Story("screen-lounge-wide", ALL_STORY_SIZES) {
        WideLounge(selectedChannelId = WIDE_CHANNEL, phonePane = PhonePane.Centre) { WideChat() }
    },
    Story("screen-lounge-wide-loading", ALL_STORY_SIZES) { WideLounge(home = WIDE_LOADING) },
    Story("screen-lounge-wide-no-text-channel", ALL_STORY_SIZES) { WideLounge(home = WIDE_VOICE_ONLY) },
    Story("screen-inbox-wide", ALL_STORY_SIZES) {
        WideInbox(selectedDmId = WIDE_DM, phonePane = PhonePane.Centre) { WideDm() }
    },
    Story("screen-inbox-wide-friends", ALL_STORY_SIZES) {
        WideInbox(friendsSelected = true, phonePane = PhonePane.Centre) { WideFriends() }
    },
    // In the call's own room: the stage is the centre, and the call bar is not shown.
    Story("screen-voice-in-centre", ALL_STORY_SIZES) {
        WideLounge(phonePane = PhonePane.Centre) { WideCall() }
    },
    // Another room's chat in the centre: the call bar is under the list. (A phone keeps it at the top.)
    Story("screen-voice-other-room", ALL_STORY_SIZES) {
        WideLounge(
            selectedChannelId = WIDE_CHANNEL,
            phonePane = PhonePane.Centre,
            callSlot = {
                CallBar("Lounge", "Connected · 5 here", muted = false, deafened = false, onMute = none, onDeafen = none, onLeave = none, onOpen = none, onResume = none)
            },
        ) { WideChat() }
    },
) + PANEL_MEMBERS_STORIES + PANEL_PINS_STORIES + PANEL_SEARCH_STORIES + PANEL_DM_STORIES + THEME_STORIES
