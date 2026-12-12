// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.CommunityAddActions
import app.semaphorechat.android.screens.CommunityAddField
import app.semaphorechat.android.screens.CommunityAddSheet
import app.semaphorechat.android.screens.CommunityAddState
import app.semaphorechat.android.screens.CommunityAddText
import app.semaphorechat.android.screens.CommunitySummary
import app.semaphorechat.android.screens.InviteCheck
import app.semaphorechat.android.screens.JoinOutcome
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.LoungeScreen

private val COMMUNITIES = listOf(
    CommunitySummary("c-couch", "Couch Co-op"),
    CommunitySummary("c-lumen", "Lumen Studio"),
)

/** The sheet over the Lounge with no community shown, as the dock's "+" opens it. */
@Composable
private fun Add(state: CommunityAddState) {
    Box(Modifier.fillMaxSize()) {
        LoungeScreen(
            Load.Ready(COMMUNITIES), null, false, "", {}, {}, {}, {}, {}, {},
            onAddCommunity = {},
            canCreateCommunity = true,
        )
        CommunityAddSheet(state, CommunityAddActions())
    }
}

private const val LINK = "https://chat.lumen.studio/#/join/k3Jd9xQ"
private const val LONG_NAME = "The Extremely Long Community Name That Never Ends, Really, Not Even Here"

/** "Add a community" (`screen-community-add-*`): the choice, Create, Join and the invite's check. */
val COMMUNITY_ADD_STORIES: List<Story> = listOf(
    Story("screen-community-add-choose") { Add(CommunityAddState.Choose(canCreate = true)) },
    Story("screen-community-add-choose-join-only") { Add(CommunityAddState.Choose(canCreate = false)) },
    Story("screen-community-add-create") { Add(CommunityAddState.Create(canGoBack = true)) },
    Story("screen-community-add-create-errors") {
        Add(
            CommunityAddState.Create(
                name = "S",
                description = "x".repeat(501),
                errors = mapOf(
                    CommunityAddField.Name to "Community name must be at least 2 characters",
                    CommunityAddField.Description to "Description must be 500 characters or less",
                ),
                canGoBack = true,
            ),
        )
    },
    Story("screen-community-add-create-busy") {
        Add(CommunityAddState.Create(name = "Synth Club", description = "Modular, analog and everything between.", busy = true))
    },
    Story("screen-community-add-create-failed") {
        Add(CommunityAddState.Create(name = LONG_NAME, error = "Couldn't reach the server. Check your connection."))
    },
    Story("screen-community-add-join") { Add(CommunityAddState.Join(canGoBack = true)) },
    Story("screen-community-add-join-not-a-link") {
        Add(CommunityAddState.Join(input = "hello there", error = CommunityAddText.NOT_A_LINK))
    },
    Story("screen-community-add-join-wrong-server") {
        Add(
            CommunityAddState.Join(
                input = "https://chat.other.org/#/join/k3Jd9xQ",
                error = "This invite is for chat.other.org, but this app is using chat.lumen.studio. Sign in to chat.other.org to use it.",
            ),
        )
    },
    Story("screen-community-add-checking") { Add(CommunityAddState.Preview("k3Jd9xQ", input = LINK)) },
    Story("screen-community-add-invite") {
        Add(CommunityAddState.Preview("k3Jd9xQ", InviteCheck.Ready("priya", "3 of 10 uses · Expires 18 Dec 2026"), input = LINK))
    },
    Story("screen-community-add-invite-joining") {
        Add(CommunityAddState.Preview("k3Jd9xQ", InviteCheck.Ready("priya", null), busy = true))
    },
    Story("screen-community-add-invite-invalid") {
        Add(CommunityAddState.Preview("k3Jd9xQ", InviteCheck.Invalid(CommunityAddText.INVALID)))
    },
    Story("screen-community-add-invite-check-failed") {
        Add(CommunityAddState.Preview("k3Jd9xQ", InviteCheck.Failed("Couldn't reach the server. Check your connection.")))
    },
    Story("screen-community-add-invite-already-member") {
        Add(
            CommunityAddState.Preview(
                "k3Jd9xQ",
                InviteCheck.Ready("priya", null),
                outcome = JoinOutcome.AlreadyMember("c-lumen", "Lumen Studio"),
            ),
        )
    },
    Story("screen-community-add-invite-banned") {
        Add(
            CommunityAddState.Preview(
                "k3Jd9xQ",
                InviteCheck.Ready("priya", null),
                outcome = JoinOutcome.Refused(CommunityAddText.banned("Couch Co-op")),
            ),
        )
    },
    Story("screen-community-add-join-failed") {
        Add(CommunityAddState.Preview("k3Jd9xQ", InviteCheck.Ready("priya", null), error = "This invite has reached its maximum uses"))
    },
)
