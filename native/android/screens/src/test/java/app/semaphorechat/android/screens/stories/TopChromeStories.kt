// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import app.semaphorechat.android.kit.LocalSheetWatch
import app.semaphorechat.android.kit.Overlay
import app.semaphorechat.android.kit.SheetWatch
import app.semaphorechat.android.screens.FullscreenShare
import app.semaphorechat.android.kit.stories.STORY_SIZES
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.kit.stories.StorySize
import app.semaphorechat.android.kit.voice.CallBar
import app.semaphorechat.android.kit.voice.IncomingCallBanner
import app.semaphorechat.android.screens.ChatConnection
import app.semaphorechat.android.screens.NewSignInNotice
import app.semaphorechat.android.screens.ShellConnectionLine
import app.semaphorechat.android.screens.SignInNotSavedNotice
import app.semaphorechat.android.screens.TopChromeLayout
import app.semaphorechat.android.screens.UpdateBanner
import app.semaphorechat.android.screens.UpdateInfo
import app.semaphorechat.android.screens.UpdateState

private val none: () -> Unit = {}
private val RELEASE = UpdateInfo("0.17.0", "https://example.test/app.apk", "0".repeat(64), 48_000_000, null)
private const val SIGN_IN = "Your account was signed in to on another device, from 203.0.113.7. If this wasn't you, change your password."

@Composable
private fun Bar() =
    CallBar("Lounge", "Connected · 5 here", muted = false, deafened = false, onMute = none, onDeafen = none, onLeave = none, onOpen = none, onResume = none)

@Composable
private fun Ringing() =
    IncomingCallBanner(name = "Priya Raman", isGroup = false, onJoin = none, onDecline = none, elsewhere = "Lounge")

@Composable
private fun OverChat(chrome: @Composable () -> Unit) = TopChromeLayout(chrome) { WideChat() }

// The phone on its side too: the rows take a share of the little height there is.
private val TOP_SIZES = STORY_SIZES + StorySize("phone-landscape", 800, 360)

val TOP_CHROME_STORIES: List<Story> = listOf(
    Story("screen-top-call-bar", TOP_SIZES) { OverChat { Bar() } },
    Story("screen-top-call-bar-offline") {
        OverChat {
            Bar()
            ShellConnectionLine(ChatConnection.Offline)
        }
    },
    Story("screen-top-update-offline") {
        OverChat {
            ShellConnectionLine(ChatConnection.Offline)
            UpdateBanner(UpdateState.Available(RELEASE), {}, {}, {}, onClose = {})
        }
    },
    Story("screen-top-call-bar-ringing", TOP_SIZES) { TopChromeLayout(chrome = { Bar() }, urgent = { Ringing() }) { WideChat() } },
    // Over a fullscreen share: the ringing call alone, on top of it.
    Story("screen-top-fullscreen-ringing", TOP_SIZES) {
        val watch = remember { SheetWatch() }
        val people = sharing(CLEAN(3), 1)
        CompositionLocalProvider(LocalSheetWatch provides watch) {
            TopChromeLayout(chrome = { Bar() }, urgent = { Ringing() }) {
                Overlay(fullscreen = true) {
                    FullscreenShare(
                        call(people = people),
                        people[1],
                        onExit = none,
                        onMute = none,
                        onDeafen = none,
                        onLeave = none,
                        onStopWatching = none,
                        onResume = none,
                    )
                }
            }
        }
    },
    Story("screen-top-new-sign-in", TOP_SIZES) { OverChat { NewSignInNotice(SIGN_IN, none, none) } },
    Story("screen-top-call-bar-new-sign-in", TOP_SIZES) {
        OverChat {
            Bar()
            NewSignInNotice(SIGN_IN, none, none)
        }
    },
    Story("screen-top-sign-in-not-saved") { OverChat { SignInNotSavedNotice(onClose = none) } },
    Story("update-banner-closable") { UpdateBanner(UpdateState.Available(RELEASE), {}, {}, {}, onClose = {}) },
)
