// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.InviteItem
import app.semaphorechat.android.screens.InviteOptions
import app.semaphorechat.android.screens.InviteStatus
import uniffi.semaphore.inviteStatus
import uniffi.semaphore.InviteStatus as CoreInviteStatus

private const val MINUTE_MS = 60_000L

/** The chip on a community invite row, by core's rule. */
internal fun communityInviteStatus(invite: InviteItem, nowMs: Long): InviteStatus = when (
    inviteStatus(invite.uses.toUInt(), invite.maxUses?.toUInt(), invite.validUntilMs, invite.disabled, nowMs)
) {
    CoreInviteStatus.ACTIVE -> InviteStatus.Active
    CoreInviteStatus.EXPIRED -> InviteStatus.Expired
    CoreInviteStatus.MAXED_OUT -> InviteStatus.UsedUp
    CoreInviteStatus.DISABLED -> InviteStatus.Disabled
}

/**
 * The invite Invite people shows on open instead of making another (no pile of links): my newest
 * active one made with the default options that has uses left. Null: make one.
 */
internal fun reusableInvite(invites: List<InviteItem>, nowMs: Long): InviteItem? {
    val defaults = InviteOptions()
    val lifetime = defaults.expiry.durationMs!!
    return invites
        .filter { invite ->
            invite.mine &&
                communityInviteStatus(invite, nowMs) == InviteStatus.Active &&
                invite.maxUses == defaults.maxUses.count &&
                invite.validUntilMs != null &&
                // Made with "7 days": its end is a week after it was made, give or take the trip.
                kotlin.math.abs(invite.validUntilMs - invite.createdAtMs - lifetime) <= MINUTE_MS
        }
        .maxByOrNull { it.createdAtMs }
}
