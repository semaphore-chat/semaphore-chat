// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.Pill
import app.semaphorechat.android.kit.PillTone
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.voice.QualityBars
import app.semaphorechat.android.kit.voice.label
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

/** Why a join failed, in the backend's classes (core's `JoinFailureClass`). */
enum class JoinFailureKind { MediaUnreachable, ServerUnreachable, Permission, NotFound, Session, ServerError, Unknown }

/**
 * A failed join, as the alert shows it: its class when core classified it (`last_failure`), else
 * only the error's own words ([fallback]). [retry] is offered where trying again can help.
 */
data class JoinFailureNotice(val kind: JoinFailureKind?, val fallback: String) {
    val title: String? get() = kind?.let(::joinFailureTitle)
    val message: String get() = kind?.let(::joinFailureMessage) ?: fallback
    val retry: Boolean
        get() = kind == null || kind == JoinFailureKind.MediaUnreachable || kind == JoinFailureKind.ServerUnreachable ||
            kind == JoinFailureKind.ServerError || kind == JoinFailureKind.Unknown
}

/** The web's `joinFailure.ts` titles. */
fun joinFailureTitle(kind: JoinFailureKind): String = when (kind) {
    JoinFailureKind.MediaUnreachable -> "Can't connect to voice"
    JoinFailureKind.ServerUnreachable -> "Can't reach the voice server"
    JoinFailureKind.Permission -> "You can't join this voice channel"
    JoinFailureKind.NotFound -> "Voice channel not found"
    JoinFailureKind.Session -> "Your session has ended"
    JoinFailureKind.ServerError -> "Voice server error"
    JoinFailureKind.Unknown -> "Couldn't join voice"
}

/** The web's `joinFailure.ts` messages. */
fun joinFailureMessage(kind: JoinFailureKind): String = when (kind) {
    JoinFailureKind.MediaUnreachable ->
        "Can't reach the voice server's media ports. Your network may be blocking UDP: try another network, " +
            "or ask your admin to check the TURN fallback."
    JoinFailureKind.ServerUnreachable ->
        "Check your internet connection. If it's working, the voice server may be down or blocked: ask your admin."
    JoinFailureKind.Permission -> "You don't have permission to connect here. Ask a moderator if you think you should."
    JoinFailureKind.NotFound -> "It may have been deleted."
    JoinFailureKind.Session -> "Sign in again to join voice."
    JoinFailureKind.ServerError -> "Something went wrong on the server. Try again in a moment."
    JoinFailureKind.Unknown -> "Something went wrong while connecting."
}

/** Desktop's `failure_label`: the class in a few words, for the details sheet. */
fun joinFailureLabel(kind: JoinFailureKind): String = when (kind) {
    JoinFailureKind.MediaUnreachable -> "Media server unreachable"
    JoinFailureKind.ServerUnreachable -> "Server unreachable"
    JoinFailureKind.Permission -> "Not allowed"
    JoinFailureKind.NotFound -> "Not found"
    JoinFailureKind.Session -> "Session expired"
    JoinFailureKind.ServerError -> "Server error"
    JoinFailureKind.Unknown -> "Unknown"
}

/**
 * The failed-join alert: the class's title and words, Retry where it can help, Details (the call
 * details sheet, with Copy report), and Dismiss.
 */
@Composable
fun JoinFailureAlert(
    notice: JoinFailureNotice,
    onRetry: () -> Unit,
    onDetails: () -> Unit,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val details = AlertAction(CallDetailsText.DETAILS, onDetails)
    Alert(
        severity = AlertSeverity.Danger,
        title = notice.title,
        message = notice.message,
        action = if (notice.retry) AlertAction("Retry", onRetry) else details,
        secondaryAction = if (notice.retry) details else null,
        onClose = onDismiss,
        modifier = modifier.testTag(CallDetailsText.FAILURE_TAG),
    )
}

/** What the engine measured (core's `MediaDiagnostics`), as plain numbers. */
data class CallMediaDetails(
    val candidateTypes: List<String> = emptyList(),
    val rttMs: Int? = null,
    val packetLossPct: Float? = null,
    val jitterMs: Int? = null,
    /** Width, height and frame rate of the largest video we send. */
    val sending: Triple<Int, Int, Int>? = null,
    val audioCodec: String? = null,
    val bitrateInKbps: Int? = null,
    val bitrateOutKbps: Int? = null,
)

/** The last failed join, as the sheet shows it: never the error's own words (those may name a host). */
data class FailedJoinDetails(val kind: JoinFailureKind, val durationMs: Long, val atMs: Long)

/** One line of core's voice event log. */
data class CallDetailsEvent(val atMs: Long, val message: String)

/**
 * The call details sheet's model: core's `VoiceDiagnosticsView` with the call's own state.
 * [call] is null when there is no call (the sheet opened from a failed join's Details).
 */
data class CallDetailsModel(
    val call: VoiceCallModel? = null,
    val status: CallStatus = CallStatus.Disconnected,
    /** The LiveKit server's host name; an IP literal reads `<addr>` ([serverHostShown]). */
    val serverHost: String? = null,
    val media: CallMediaDetails? = null,
    val lastFailure: FailedJoinDetails? = null,
    val events: List<CallDetailsEvent> = emptyList(),
)

/**
 * The Server row's value: the host name as it is, or `<addr>` for an IP literal (IPv4, or IPv6
 * with or without the brackets a port needs). A pure text check: nothing is resolved, no DNS.
 */
fun serverHostShown(host: String?): String? {
    val text = host?.trim().orEmpty()
    if (text.isEmpty()) return host
    return if (isIpLiteral(text)) "<addr>" else host
}

private val IPV4 = Regex("""^\d{1,3}(?:\.\d{1,3}){3}$""")
private val IPV6_GROUP = Regex("""[0-9A-Fa-f]{1,4}""")
private val PORT_SUFFIX = Regex(""":\d{1,5}""")

private fun isIpv4(text: String): Boolean =
    IPV4.matches(text) && text.split('.').all { it.toInt() in 0..255 }

private fun isIpv6(text: String): Boolean {
    // A zone id (`fe80::1%wlan0`) names the interface, not another address.
    val address = text.substringBefore('%')
    if (address.isEmpty()) return false
    val split = address.indexOf("::")
    if (split >= 0 && address.indexOf("::", split + 1) >= 0) return false
    val head = if (split >= 0) address.substring(0, split) else address
    val tail = if (split >= 0) address.substring(split + 2) else ""
    fun groups(part: String): List<String> = if (part.isEmpty()) emptyList() else part.split(':')
    val all = groups(head) + groups(tail)
    if (all.isEmpty()) return split >= 0
    // An IPv4 tail (`::ffff:192.0.2.1`) is two 16-bit groups.
    val normalized = all.mapIndexed { index, group ->
        if (index == all.lastIndex && group.contains('.')) {
            if (!isIpv4(group)) return false
            null
        } else {
            group
        }
    }
    if (normalized.any { it != null && !IPV6_GROUP.matches(it) }) return false
    val count = normalized.count { it == null } * 2 + normalized.count { it != null }
    return if (split >= 0) count <= 7 else count == 8
}

private fun isIpLiteral(text: String): Boolean {
    if (text.startsWith("[")) {
        val end = text.indexOf(']')
        if (end <= 1) return false
        val after = text.substring(end + 1)
        if (after.isNotEmpty() && !PORT_SUFFIX.matches(after)) return false
        return isIpv6(text.substring(1, end))
    }
    if (isIpv4(text) || isIpv6(text)) return true
    val colon = text.lastIndexOf(':')
    if (colon <= 0) return false
    val port = text.substring(colon + 1)
    if (port.isEmpty() || port.length > 5 || !port.all(Char::isDigit)) return false
    val address = text.substring(0, colon)
    return isIpv4(address) || isIpv6(address)
}

/** The sheet's words and test tags. */
object CallDetailsText {
    const val TITLE = "Call details"
    const val MENU_TITLE = "Call options"
    const val MORE = "More call options"
    const val COPY = "Copy report"
    const val COPIED = "Report copied"
    const val DETAILS = "Details"
    const val SHEET_TAG = "call-details"
    const val FAILURE_TAG = "join-failure"
    const val DASH = "—"
}

/** Desktop's status words. */
fun statusLabel(status: CallStatus): String = when (status) {
    CallStatus.Disconnected -> "Disconnected"
    CallStatus.Connecting -> "Connecting"
    CallStatus.Connected -> "Connected"
    CallStatus.Reconnecting -> "Reconnecting"
}

/** `HH:mm:ss` in [zone]: when an event or a failure happened. */
fun detailsClock(atMs: Long, zone: ZoneId = ZoneId.systemDefault()): String =
    DateTimeFormatter.ofPattern("HH:mm:ss", Locale.ENGLISH).format(Instant.ofEpochMilli(atMs).atZone(zone))

/**
 * An event line as the sheet shows it: up to the first ": ". Core writes a failed join as
 * "join failed (Class): <the error>", and the error's own words may name a host or an address:
 * those go only into the copied report, where core redacts them.
 */
fun eventShown(message: String): String = message.substringBefore(": ")

/** The Media section's rows, label and value, desktop's wording. */
fun mediaRows(media: CallMediaDetails): List<Pair<String, String>> {
    val dash = CallDetailsText.DASH
    fun kbps(value: Int?) = value?.let { "$it kbps" } ?: dash
    return buildList {
        add("ICE candidates" to media.candidateTypes.joinToString(", ").ifEmpty { dash })
        add("Round trip" to (media.rttMs?.let { "$it ms" } ?: dash))
        add("Packet loss" to (media.packetLossPct?.let { String.format(Locale.ENGLISH, "%.1f%%", it) } ?: dash))
        add("Jitter" to (media.jitterMs?.let { "$it ms" } ?: dash))
        media.sending?.let { (width, height, fps) -> add("Sending" to "${width}x$height · $fps fps") }
        add("Audio codec" to (media.audioCodec ?: dash))
        add("Bitrate" to "${kbps(media.bitrateInKbps)} in / ${kbps(media.bitrateOutKbps)} out")
    }
}

/** "1.2 s": how long a failed join took. */
fun durationText(durationMs: Long): String = String.format(Locale.ENGLISH, "%.1f s", durationMs / 1000.0)

/** The call view's overflow: one sheet of call options (Call details). */
@Composable
fun CallMenuSheet(open: Boolean, onCallDetails: () -> Unit, onClose: () -> Unit) {
    Sheet(open = open, onClose = onClose, title = CallDetailsText.MENU_TITLE) {
        ListRow(
            primary = CallDetailsText.TITLE,
            secondary = "Connection numbers and a report to copy",
            leading = { app.semaphorechat.android.kit.Icon(Icons.Info) },
            onClick = onCallDetails,
            chevron = true,
        )
    }
}

/**
 * The call details sheet (desktop's voice debug panel, the web's `RoomDebugSheet`): the
 * connection, what the engine measures, the mic, the last failed join and core's event log, with
 * Copy report. The host refreshes the numbers while it is open.
 */
@Composable
fun CallDetailsSheet(
    open: Boolean,
    model: CallDetailsModel?,
    onCopy: () -> Unit,
    onClose: () -> Unit,
    zone: ZoneId = ZoneId.systemDefault(),
) {
    Sheet(
        open = open && model != null,
        onClose = onClose,
        title = CallDetailsText.TITLE,
        modifier = Modifier.testTag(CallDetailsText.SHEET_TAG),
    ) {
        if (model == null) return@Sheet
        Column(
            Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
        ) {
            Button(
                CallDetailsText.COPY,
                onClick = onCopy,
                variant = ButtonVariant.Soft,
                size = ButtonSize.Sm,
                startIcon = Icons.Copy,
            )
            CallDetailsBody(model, zone)
        }
    }
}

@Composable
private fun CallDetailsBody(model: CallDetailsModel, zone: ZoneId) {
    val call = model.call
    Section("Connection") {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
        ) {
            Pill(statusLabel(model.status), tone = statusTone(model.status), dot = true, small = true)
            call?.reconnectAttempt?.let { Pill("Rejoin attempt $it", tone = PillTone.Warning, small = true) }
        }
        if (call != null) {
            val quality = call.selfQuality()
            DetailRow("Your connection") {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
                ) {
                    QualityBars(quality, announce = false)
                    Text(quality.label(), variant = TextVariant.Meta, tone = TextTone.Secondary)
                }
            }
            DetailRow("Participants", call.participants.size.toString())
        }
        DetailRow("Server", model.serverHost ?: CallDetailsText.DASH)
        call?.error?.let { DetailRow("Error", it) }
    }
    if (call != null) {
        Section("Media") {
            val media = model.media
            if (media == null) {
                Text("No measurements yet.", variant = TextVariant.Meta, tone = TextTone.Secondary)
            } else {
                mediaRows(media).forEach { (label, value) -> DetailRow(label, value) }
            }
        }
        Section("Microphone") {
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                when {
                    !call.micAllowed -> Pill("no permission", tone = PillTone.Warning, small = true)
                    call.muted -> Pill("muted", tone = PillTone.Warning, small = true)
                    else -> Pill("live", tone = PillTone.Positive, small = true)
                }
                if (call.serverMuted) Pill("server muted", tone = PillTone.Danger, small = true)
                if (call.deafened) Pill("deafened", tone = PillTone.Warning, small = true)
            }
        }
    }
    model.lastFailure?.let { failure ->
        Section("Last failed join") {
            DetailRow("Why", joinFailureLabel(failure.kind))
            DetailRow("After", durationText(failure.durationMs))
            DetailRow("At", detailsClock(failure.atMs, zone))
        }
    }
    Section("Events (${model.events.size})") {
        if (model.events.isEmpty()) {
            Text("Nothing yet.", variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
        model.events.forEach { event ->
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                Text(detailsClock(event.atMs, zone), variant = TextVariant.Meta, tone = TextTone.Dim)
                Text(eventShown(event.message), variant = TextVariant.Meta)
            }
        }
    }
}

private fun statusTone(status: CallStatus): PillTone = when (status) {
    CallStatus.Connected -> PillTone.Positive
    CallStatus.Connecting, CallStatus.Reconnecting -> PillTone.Warning
    CallStatus.Disconnected -> PillTone.Neutral
}

@Composable
private fun Section(title: String, content: @Composable () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
        Text(title, variant = TextVariant.Section, heading = true)
        content()
    }
}

@Composable
private fun DetailRow(label: String, value: String) = DetailRow(label) {
    Text(value, variant = TextVariant.Meta)
}

/** A label on the start and its value on the end, one line each (desktop's `row`). */
@Composable
private fun DetailRow(label: String, value: @Composable () -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.weight(2f)) { Text(label, variant = TextVariant.Meta, tone = TextTone.Secondary) }
        // The value takes the wider share and wraps there: a long error stays in its column.
        Box(Modifier.weight(3f), contentAlignment = Alignment.CenterEnd) { value() }
    }
}
