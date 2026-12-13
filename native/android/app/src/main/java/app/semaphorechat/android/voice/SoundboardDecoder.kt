// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import android.media.AudioFormat
import app.semaphorechat.android.screens.CallSoundboardText
import android.media.MediaCodec
import android.media.MediaDataSource
import android.media.MediaExtractor
import android.media.MediaFormat
import java.nio.ByteOrder

/** Turns a soundboard file into a [SoundboardClip]; throws with a reason fit to show when it can't. */
fun interface SoundboardDecoder {
    fun decode(bytes: ByteArray): SoundboardClip
}

/**
 * [SoundboardDecoder] over the platform's own codecs (MediaExtractor and MediaCodec): the formats
 * the server takes (MP3, WAV, OGG, WebM and AAC) all have a decoder on every Android this app
 * runs on. Channels are averaged to mono; the clip keeps the file's rate, and the mixer resamples.
 */
class PlatformSoundboardDecoder : SoundboardDecoder {
    override fun decode(bytes: ByteArray): SoundboardClip {
        val extractor = MediaExtractor()
        var codec: MediaCodec? = null
        try {
            extractor.setDataSource(ClipSource(bytes))
            val track = (0 until extractor.trackCount).firstOrNull {
                extractor.getTrackFormat(it).getString(MediaFormat.KEY_MIME)?.startsWith("audio/") == true
            } ?: throw IllegalArgumentException(CallSoundboardText.UNREADABLE)
            extractor.selectTrack(track)
            val format = extractor.getTrackFormat(track)
            var rate = format.getInteger(MediaFormat.KEY_SAMPLE_RATE)
            var channels = format.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
            var encoding = AudioFormat.ENCODING_PCM_16BIT
            val mime = format.getString(MediaFormat.KEY_MIME)!!
            codec = MediaCodec.createDecoderByType(mime).apply {
                configure(format, null, null, 0)
                start()
            }
            val out = PcmCollector()
            val info = MediaCodec.BufferInfo()
            var inputDone = false
            var outputDone = false
            while (!outputDone) {
                if (!inputDone) {
                    val index = codec.dequeueInputBuffer(TIMEOUT_US)
                    if (index >= 0) {
                        val buffer = codec.getInputBuffer(index)!!
                        val size = extractor.readSampleData(buffer, 0)
                        if (size < 0) {
                            codec.queueInputBuffer(index, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                            inputDone = true
                        } else {
                            codec.queueInputBuffer(index, 0, size, extractor.sampleTime, 0)
                            extractor.advance()
                        }
                    }
                }
                val index = codec.dequeueOutputBuffer(info, TIMEOUT_US)
                when {
                    index == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {
                        val changed = codec.outputFormat
                        rate = changed.getInteger(MediaFormat.KEY_SAMPLE_RATE)
                        channels = changed.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
                        if (changed.containsKey(MediaFormat.KEY_PCM_ENCODING)) {
                            encoding = changed.getInteger(MediaFormat.KEY_PCM_ENCODING)
                        }
                    }
                    index >= 0 -> {
                        val buffer = codec.getOutputBuffer(index)!!.order(ByteOrder.nativeOrder())
                        buffer.position(info.offset)
                        buffer.limit(info.offset + info.size)
                        out.add(buffer, channels, encoding)
                        codec.releaseOutputBuffer(index, false)
                        if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) outputDone = true
                        if (out.size > MAX_SECONDS * rate) throw IllegalArgumentException(CallSoundboardText.TOO_LONG)
                    }
                }
            }
            if (out.size == 0 || rate <= 0) throw IllegalArgumentException(CallSoundboardText.UNREADABLE)
            return SoundboardClip(out.toArray(), rate)
        } catch (refused: IllegalArgumentException) {
            throw refused
        } catch (failed: Exception) {
            throw IllegalArgumentException(CallSoundboardText.UNREADABLE, failed)
        } finally {
            runCatching { codec?.stop() }
            runCatching { codec?.release() }
            extractor.release()
        }
    }

    /** A file in memory, for the extractor. */
    private class ClipSource(private val bytes: ByteArray) : MediaDataSource() {
        override fun readAt(position: Long, buffer: ByteArray, offset: Int, size: Int): Int {
            if (position >= bytes.size) return -1
            val count = minOf(size.toLong(), bytes.size - position).toInt()
            System.arraycopy(bytes, position.toInt(), buffer, offset, count)
            return count
        }

        override fun getSize(): Long = bytes.size.toLong()

        override fun close() = Unit
    }

    private companion object {
        const val TIMEOUT_US = 10_000L

        /** Longer than any sound the server takes (1 MiB); a file that decodes longer is refused. */
        const val MAX_SECONDS = 60

    }
}

/** Decoded PCM, averaged to mono, in 16-bit range. */
internal class PcmCollector {
    private var samples = FloatArray(48_000)
    var size = 0
        private set

    /** Adds [buffer]'s interleaved frames of [channels] in [encoding] (16-bit or float PCM). */
    fun add(buffer: java.nio.ByteBuffer, channels: Int, encoding: Int) {
        val perChannel = maxOf(1, channels)
        if (encoding == AudioFormat.ENCODING_PCM_FLOAT) {
            val floats = buffer.asFloatBuffer()
            while (floats.remaining() >= perChannel) {
                var sum = 0f
                repeat(perChannel) { sum += floats.get() }
                push(sum / perChannel * 32_767f)
            }
        } else {
            val shorts = buffer.asShortBuffer()
            while (shorts.remaining() >= perChannel) {
                var sum = 0f
                repeat(perChannel) { sum += shorts.get() }
                push(sum / perChannel)
            }
        }
    }

    private fun push(sample: Float) {
        if (size == samples.size) samples = samples.copyOf(samples.size * 2)
        samples[size++] = sample
    }

    fun toArray(): FloatArray = samples.copyOf(size)
}
