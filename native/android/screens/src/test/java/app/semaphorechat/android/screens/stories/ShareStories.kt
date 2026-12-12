// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.kit.stories.WithImages
import app.semaphorechat.android.screens.ChannelIcon
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.CommunitySummary
import app.semaphorechat.android.screens.InboxActions
import app.semaphorechat.android.screens.InboxCounts
import app.semaphorechat.android.screens.InboxModel
import app.semaphorechat.android.screens.InboxScreen
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.ShareRow
import app.semaphorechat.android.screens.ShareRowLook
import app.semaphorechat.android.screens.ShareSection
import app.semaphorechat.android.screens.ShareSheet
import app.semaphorechat.android.screens.ShareSheetActions
import app.semaphorechat.android.screens.ShareSheetModel
import app.semaphorechat.android.screens.ShareTarget
import app.semaphorechat.android.screens.ShareText

private const val NOW = 1_789_763_400_000L
private val none: () -> Unit = {}
private val ignore: (String) -> Unit = {}

private val COMMUNITIES = Load.Ready(listOf(CommunitySummary("c-couch", "Couch Co-op"), CommunitySummary("c-lumen", "Lumen Studio")))

@Composable
private fun Under() = InboxScreen(
    COMMUNITIES,
    InboxModel(counts = InboxCounts(), dms = Load.Ready(emptyList()), mentions = Load.Ready(emptyList())),
    ChatFormat.fixed(NOW),
    InboxActions(),
    false,
    "",
    ignore,
    ignore,
    none,
    none,
)

private const val LONG = "A channel name long enough that it can never fit on one phone row at all"

private val PRIYA = ShareRow(ShareTarget.Dm("dm-priya"), "Priya Raman", ShareRowLook.Person("u-priya", "avatar-warm-priya"))
private val SAM = ShareRow(ShareTarget.Dm("dm-sam"), "Sam", ShareRowLook.Person("u-sam"))
private val CREW = ShareRow(ShareTarget.Dm("dm-launch"), "Launch crew 🚀", ShareRowLook.Group)
private val GENERAL = ShareRow(ShareTarget.Channel("c-couch", "ch-general"), "general", ShareRowLook.Channel(ChannelIcon.Hash), "Couch Co-op")
private val SHOTS = ShareRow(ShareTarget.Channel("c-lumen", "ch-shots"), "shots", ShareRowLook.Channel(ChannelIcon.Lock), "Lumen Studio")
private val NEWS = ShareRow(ShareTarget.Channel("c-lumen", "ch-news"), "announcements", ShareRowLook.Channel(ChannelIcon.Megaphone), "Lumen Studio")
private val LONG_ROW = ShareRow(ShareTarget.Channel("c-couch", "ch-long"), LONG, ShareRowLook.Channel(ChannelIcon.Hash), "Couch Co-op")

private val ALL = listOf(
    ShareSection(ShareText.RECENT, listOf(PRIYA, GENERAL, CREW)),
    ShareSection(ShareText.DIRECT_MESSAGES, listOf(PRIYA, CREW, SAM)),
    ShareSection("Couch Co-op", listOf(GENERAL.copy(detail = null), LONG_ROW.copy(detail = null))),
    ShareSection("Lumen Studio", listOf(NEWS.copy(detail = null), SHOTS.copy(detail = null))),
)

private val PHOTOS = ShareText.summary(null, listOf("IMG_2041.jpg", "IMG_2042.jpg", "IMG_2043.jpg"))

@Composable
private fun Picker(model: ShareSheetModel) {
    Under()
    WithImages { ShareSheet(open = true, model = model, actions = ShareSheetActions()) }
}

val SHARE_STORIES: List<Story> = listOf(
    Story("screen-share-ready") { Picker(ShareSheetModel(PHOTOS, total = 3, copied = 3, sections = ALL)) },
    Story("screen-share-text") {
        Picker(ShareSheetModel(ShareText.summary("https://example.com/a-long-article-about-coffee and what it says", emptyList()), sections = ALL))
    },
    Story("screen-share-copying") { Picker(ShareSheetModel(PHOTOS, copying = true, copied = 1, total = 3, sections = ALL)) },
    Story("screen-share-loading") { Picker(ShareSheetModel(PHOTOS, loading = true)) },
    Story("screen-share-search") {
        Picker(ShareSheetModel(PHOTOS, query = "sh", sections = listOf(ShareSection("Lumen Studio", listOf(SHOTS.copy(detail = null))))))
    },
    Story("screen-share-no-match") { Picker(ShareSheetModel(PHOTOS, query = "zzz")) },
    Story("screen-share-nothing") { Picker(ShareSheetModel(PHOTOS)) },
    Story("screen-share-problem") {
        Picker(ShareSheetModel(ShareText.summary(null, listOf("holiday.mp4")), problem = "File \"holiday.mp4\" exceeds the 100 MB size limit", sections = ALL))
    },
    Story("screen-share-too-many") {
        Picker(ShareSheetModel(ShareText.summary("Look at these", emptyList()), problem = "Maximum 10 files per message", sections = ALL))
    },
)
