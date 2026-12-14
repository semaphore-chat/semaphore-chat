// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.stories

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.chat.GifAllow
import app.semaphorechat.android.kit.chat.GifItem
import app.semaphorechat.android.kit.chat.GifPanel
import app.semaphorechat.android.kit.chat.GifPicker
import app.semaphorechat.android.kit.chat.GifPickerText
import app.semaphorechat.android.kit.chat.LocalRemotePictures
import app.semaphorechat.android.kit.chat.RemotePicture
import app.semaphorechat.android.kit.chat.RemotePictures
import kotlinx.coroutines.flow.MutableStateFlow

/** Previews for the stories: each its own colours; "slow" ones stay loading and "broken" ones fail. */
@Composable
private fun WithGifPreviews(content: @Composable () -> Unit) {
    val palette = Kit.palette
    val pictures = remember(palette) {
        val looks = listOf(
            storyImage(200, 150, palette.accent, palette.surface),
            storyImage(200, 150, palette.positive, palette.surface),
            storyImage(200, 150, palette.warning, palette.accent),
            storyImage(150, 200, palette.danger, palette.surface),
        )
        RemotePictures { url, _ ->
            MutableStateFlow(
                when {
                    "slow" in url -> RemotePicture.Loading
                    "broken" in url -> RemotePicture.Failed
                    else -> RemotePicture.Still(looks[(url.filter { it.isDigit() }.toIntOrNull() ?: 0) % looks.size])
                },
            )
        }
    }
    CompositionLocalProvider(LocalRemotePictures provides pictures) { content() }
}

private fun gifs(count: Int, odd: Boolean = false): List<GifItem> = (1..count).map { n ->
    val url = when {
        odd && n == 2 -> "https://media.example/slow-$n.gif"
        odd && n == 3 -> "https://media.example/broken-$n.gif"
        else -> "https://media.example/gif-$n.gif"
    }
    GifItem("g$n", "Fixture GIF $n", url)
}

/** The picker as the composer's panel shows it, in a sheet's room. */
@Composable
private fun Picker(panel: GifPanel, query: String = "") {
    WithGifPreviews {
        Sheet(open = true, onClose = {}, title = GifPickerText.TAB) {
            GifPicker(panel, query, onQueryChange = {}, onPick = {}, onLoadMore = {}, onRetry = {}, onAllow = {}, modifier = Modifier.weight(1f))
        }
    }
}

val GIF_KIT_STORIES: List<Story> = listOf(
    // The featured list: two to a row on a phone, cropped to fit; one still loading, one failed.
    Story("kit-gif-picker") { Picker(GifPanel.Results(gifs(10, odd = true), more = true)) },
    Story("kit-gif-picker-search") { Picker(GifPanel.Results(gifs(3)), query = "cat") },
    // The next page on its way: the spinner over the attribution.
    Story("kit-gif-picker-loading-more") { Picker(GifPanel.Results(gifs(4), more = true, loadingMore = true)) },
    // The next page failed: said in the footer, with Try again; nothing asks again by itself.
    Story("kit-gif-picker-more-failed") { Picker(GifPanel.Results(gifs(4), more = true, moreFailed = true)) },
    Story("kit-gif-picker-loading") { Picker(GifPanel.Loading) },
    Story("kit-gif-picker-empty") { Picker(GifPanel.Results(emptyList()), query = "qqqq") },
    Story("kit-gif-picker-failed") { Picker(GifPanel.Failed("The server couldn't be reached.")) },
    // Pictures from other sites off: the notice, and Allow as the settings allow it.
    Story("kit-gif-picker-notice") { Picker(GifPanel.Notice(GifAllow.Ready)) },
    Story("kit-gif-picker-notice-waiting") { Picker(GifPanel.Notice(GifAllow.Waiting)) },
    Story("kit-gif-picker-notice-saving") { Picker(GifPanel.Notice(GifAllow.Saving)) },
    Story("kit-gif-picker-notice-read-failed") { Picker(GifPanel.Notice(GifAllow.ReadFailed)) },
)
