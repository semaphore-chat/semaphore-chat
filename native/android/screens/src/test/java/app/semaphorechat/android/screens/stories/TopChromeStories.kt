// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.kit.voice.CallBar
import app.semaphorechat.android.kit.voice.IncomingCallBanner
import app.semaphorechat.android.screens.ChatConnection
import app.semaphorechat.android.screens.DesktopSignInNotice
import app.semaphorechat.android.screens.ShellConnectionLine
import app.semaphorechat.android.screens.SignInNotSavedNotice
import app.semaphorechat.android.screens.TopChromeLayout
import app.semaphorechat.android.screens.UpdateBanner
import app.semaphorechat.android.screens.UpdateInfo
import app.semaphorechat.android.screens.UpdateState

private val none: () -> Unit = {}
private val RELEASE = UpdateInfo("0.17.0", "https://example.test/app.apk", "0".repeat(64), 48_000_000, null)
private const val SIGN_IN = "A desktop app signed in to your account from 203.0.113.7. If this wasn't you, change your password."

@Composable
private fun Bar() =
    CallBar("Lounge", "Connected · 5 here", muted = false, deafened = false, onMute = none, onDeafen = none, onLeave = none, onOpen = none, onResume = none)

@Composable
private fun OverChat(chrome: @Composable () -> Unit) = TopChromeLayout(chrome) { WideChat() }

val TOP_CHROME_STORIES: List<Story> = listOf(
    Story("screen-top-call-bar") { OverChat { Bar() } },
    Story("screen-top-call-bar-offline") {
        OverChat {
            Bar()
            ShellConnectionLine(ChatConnection.Offline)
        }
    },
    Story("screen-top-call-bar-update") {
        OverChat {
            Bar()
            UpdateBanner(UpdateState.Available(RELEASE), {}, {}, {}, onClose = {})
        }
    },
    Story("screen-top-call-bar-ringing") {
        OverChat {
            Bar()
            IncomingCallBanner(name = "Priya Raman", isGroup = false, onJoin = none, onDecline = none, elsewhere = "Lounge")
        }
    },
    Story("screen-top-desktop-sign-in") { OverChat { DesktopSignInNotice(SIGN_IN, none, none) } },
    Story("screen-top-sign-in-not-saved") { OverChat { SignInNotSavedNotice(onClose = none) } },
    Story("update-banner-closable") { UpdateBanner(UpdateState.Available(RELEASE), {}, {}, {}, onClose = {}) },
)
