// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.voice

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.standOutFill

/** The words of a ring, shared by the banner, the DM's prompt and the full-screen ring. */
object IncomingCallText {
    fun calling(name: String): String = "${name.ifBlank { "Someone" }} is calling…"

    fun kind(isGroup: Boolean): String = if (isGroup) "Incoming group call" else "Incoming voice call"

    /** Joining leaves the call you are in (the web's `DmCallPrompt`). */
    fun movesYou(from: String): String = "Joining moves you from $from"

    const val JOIN = "Join"
    const val ANSWER = "Answer"
    const val DECLINE = "Decline"

    /** The full-screen screen after an answer from a headset, car or watch, until the call is joined. */
    const val ANSWERING = "Answering…"
}

/**
 * A DM call ringing for you while the app is open (the web's ring banner and `DmCallPrompt`'s
 * ringing state): who is calling, Join and Decline. [elsewhere] is the call you are in, when you
 * are in one: Join says it moves you from there. Announced politely when it appears.
 */
@Composable
fun IncomingCallBanner(
    name: String,
    isGroup: Boolean,
    onJoin: () -> Unit,
    onDecline: () -> Unit,
    modifier: Modifier = Modifier,
    elsewhere: String? = null,
    /** The caller's avatar file id ([Avatar]'s `picture`): a 1:1 call's; a group shows its initials. */
    picture: String? = null,
) {
    val palette = Kit.palette
    Column(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(Tokens.Radius.Card))
            .background(palette.standOutFill(Kit.surface))
            .padding(Tokens.Space.Md)
            .semantics { liveRegion = LiveRegionMode.Polite },
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
            Avatar(name.ifBlank { "?" }, size = AvatarSize.Md, decorative = true, picture = picture)
            Column(Modifier.weight(1f)) {
                Text(IncomingCallText.calling(name), variant = TextVariant.BodyStrong, truncate = true)
                Text(IncomingCallText.kind(isGroup), variant = TextVariant.Meta, tone = TextTone.Secondary)
            }
        }
        elsewhere?.let { Text(IncomingCallText.movesYou(it), variant = TextVariant.Meta, tone = TextTone.Secondary) }
        Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            Button(
                IncomingCallText.DECLINE,
                onClick = onDecline,
                variant = ButtonVariant.Danger,
                startIcon = Icons.PhoneOff,
                modifier = Modifier.weight(1f),
                fullWidth = true,
            )
            Button(
                IncomingCallText.JOIN,
                onClick = onJoin,
                variant = ButtonVariant.Positive,
                startIcon = Icons.Phone,
                modifier = Modifier.weight(1f),
                fullWidth = true,
            )
        }
    }
}

/**
 * The full-screen ring (a locked or idle phone's, from the call notification's full-screen
 * intent): who is calling, large, and Decline and Answer at the bottom, where a thumb is.
 */
@Composable
fun IncomingCallScreen(
    name: String,
    isGroup: Boolean,
    onAnswer: () -> Unit,
    onDecline: () -> Unit,
    modifier: Modifier = Modifier,
    /** The caller's avatar file id, as [IncomingCallBanner]'s. */
    picture: String? = null,
    /** The call was answered from a headset, car or watch and is being joined: no buttons, "Answering…". */
    answering: Boolean = false,
) {
    // The caller's name and line sit on the page itself: the ground, not a theme's frame.
    Box(modifier.fillMaxSize().background(Kit.palette.ground).safeDrawingPadding().padding(Tokens.Space.Lg)) {
        Column(
            Modifier.fillMaxWidth().align(Alignment.TopCenter).padding(top = Tokens.Space.Xl),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
        ) {
            Avatar(name.ifBlank { "?" }, size = AvatarSize.Xl, decorative = true, picture = picture)
            Box(Modifier.semantics { liveRegion = LiveRegionMode.Polite }) {
                Text(IncomingCallText.calling(name), variant = TextVariant.Title, heading = true)
            }
            Text(if (answering) IncomingCallText.ANSWERING else IncomingCallText.kind(isGroup), tone = TextTone.Secondary)
        }
        if (!answering) Column(Modifier.fillMaxWidth().align(Alignment.BottomCenter)) {
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
                Button(
                    IncomingCallText.DECLINE,
                    onClick = onDecline,
                    variant = ButtonVariant.Danger,
                    size = ButtonSize.Lg,
                    startIcon = Icons.PhoneOff,
                    modifier = Modifier.weight(1f),
                    fullWidth = true,
                )
                Button(
                    IncomingCallText.ANSWER,
                    onClick = onAnswer,
                    variant = ButtonVariant.Positive,
                    size = ButtonSize.Lg,
                    startIcon = Icons.Phone,
                    modifier = Modifier.weight(1f),
                    fullWidth = true,
                )
            }
            Spacer(Modifier.height(Tokens.Space.Md))
        }
    }
}
