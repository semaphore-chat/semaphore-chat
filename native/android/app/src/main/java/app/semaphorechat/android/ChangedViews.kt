// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import uniffi.semaphore.ViewKey

/**
 * What one burst's changed views mean for what [CoreStore] reads itself. The one `when` has no
 * `else`, so a view core adds doesn't compile until it is listed here with who reads it.
 */
internal class ChangedViews(views: Set<ViewKey>) {
    var session = false
        private set
    var rail = false
        private set
    var directMessages = false
        private set
    var friends = false
        private set
    var notifications = false
        private set
    var browserSignIn = false
        private set
    var codeSignIn = false
        private set

    /** Community ids, except [privateMembers] (channel ids) and [profiles] (user ids). */
    val channels = mutableSetOf<String>()
    val mentionables = mutableSetOf<String>()
    val members = mutableSetOf<String>()
    val roleStyles = mutableSetOf<String>()
    val privateMembers = mutableSetOf<String>()
    val profiles = mutableSetOf<String>()

    init {
        views.forEach(::add)
    }

    private fun add(view: ViewKey) {
        when (view) {
            // Read by CoreStore from what is collected here.
            ViewKey.Session -> session = true
            ViewKey.Rail -> rail = true
            ViewKey.DirectMessages -> directMessages = true
            ViewKey.Friends -> friends = true
            ViewKey.Notifications -> notifications = true
            ViewKey.BrowserSignIn -> browserSignIn = true
            ViewKey.CodeSignIn -> codeSignIn = true
            is ViewKey.Channels -> channels += view.communityId
            is ViewKey.Mentionables -> mentionables += view.communityId
            is ViewKey.Members -> members += view.communityId
            is ViewKey.RoleStyles -> roleStyles += view.communityId
            is ViewKey.PrivateMembers -> privateMembers += view.channelId
            is ViewKey.Profile -> profiles += view.userId

            // Read again on every burst, whatever changed.
            ViewKey.Communities, ViewKey.Appearance, is ViewKey.Typing, is ViewKey.Thread,
            is ViewKey.UnreadMarker, is ViewKey.ReactionUsers, is ViewKey.Gifs,
            -> Unit

            // Read by the store or host that watches it, which gets the whole set (`E2ee` by
            // `E2eeStore`, whether or not Settings is open).
            ViewKey.Voice, ViewKey.IncomingCall, ViewKey.NotificationSettings, ViewKey.Sessions,
            ViewKey.ProfileEdit, ViewKey.InstancePermissions, is ViewKey.InvitePreview,
            is ViewKey.Pins, is ViewKey.ChannelModeration, is ViewKey.ChannelNotifyLevel,
            is ViewKey.ChannelOverwrites, is ViewKey.DmPeerReads, is ViewKey.SeenBy, is ViewKey.Search,
            is ViewKey.Soundboard, is ViewKey.EntranceSound, is ViewKey.CommunitySettings, is ViewKey.CommunityPermissions,
            is ViewKey.AliasGroups, is ViewKey.AliasGroup, is ViewKey.CustomEmoji, is ViewKey.Webhooks,
            is ViewKey.Invites, is ViewKey.Roles, is ViewKey.RoleMembers, is ViewKey.MemberRoles,
            is ViewKey.ModerationTarget, is ViewKey.Bans, is ViewKey.Timeouts, is ViewKey.ModerationLog,
            ViewKey.AdminDashboard, ViewKey.InstanceSettings, is ViewKey.AdminUsers, is ViewKey.AdminUser,
            is ViewKey.AdminUserRoles, is ViewKey.AdminStorage, is ViewKey.AdminCommunities,
            is ViewKey.AdminCommunity, ViewKey.AdminInvites, ViewKey.InstanceRoles,
            is ViewKey.InstanceRoleUsers, ViewKey.E2ee,
            -> Unit

            // Read by the upload watch, which `EventPipe.outgoing` tells.
            ViewKey.Outgoing,
            -> Unit

            // Ignored on Android:
            // Android never shows a code.
            ViewKey.ShowCode,
            // The counts it shows come with `Rail` and the lists.
            ViewKey.Badge,
            // No spelling dictionary of its own: the keyboard's.
            ViewKey.Dictionary,
            // No clips or replay on Android (#1184).
            ViewKey.Clips, is ViewKey.UserClips, ViewKey.ReplaySession,
            // The call details sheet reads diagnostics itself while it is open.
            ViewKey.VoiceDiagnostics,
            -> Unit
        }
    }
}
