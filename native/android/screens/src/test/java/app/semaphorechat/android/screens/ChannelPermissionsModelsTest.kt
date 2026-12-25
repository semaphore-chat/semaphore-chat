// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** A channel's Permissions page: when it saves and when it is offered. The rules are core's. */
class ChannelPermissionsModelsTest {
    private val roles = listOf(
        PresetRole("owner", "Owner", belowMe = false),
        PresetRole("admin", "Admin", belowMe = false),
        PresetRole("mods", "Mods", belowMe = true),
        PresetRole("member", "Member", belowMe = true),
    )

    private val info = ChannelPermissionsInfo(editable = true, roles = roles)

    private val access = AccessModel(PresetChoice(PresetCard.Normal), PresetCard.Normal)

    @Test
    fun saveNeedsADirtyDraftTheRightAndNothingInTheWay() {
        val dirty = ChannelPermissionsModel(ChannelAdminItem("c", "general"), Load.Ready(info), access.copy(dirty = true))
        assertTrue(dirty.canSave)
        assertFalse(dirty.copy(access = access).dirty)
        assertFalse(dirty.copy(saving = true).canSave)
        assertFalse(dirty.copy(readingAgain = true).canSave)
        assertFalse(dirty.copy(info = Load.Ready(info.copy(editable = false))).canSave)
        assertFalse(dirty.copy(access = access.copy(dirty = true, hidesMe = true)).canSave)
        assertFalse(dirty.copy(roleLoading = "A new role is still loading.").canSave)
    }

    @Test
    fun permissionsAreOfferedWithTheChannelsCapabilityOnly() {
        val rights = ChannelRights()
        assertTrue(canManagePermissions(ChannelAdminItem("c", "general", managePermissions = true)))
        assertFalse(canManagePermissions(ChannelAdminItem("c", "general", managePermissions = null)))
        assertTrue(canOpenChannel(ChannelAdminItem("c", "general", managePermissions = true), rights))
        assertFalse(canOpenChannel(ChannelAdminItem("c", "general", managePermissions = false), rights))
    }
}
