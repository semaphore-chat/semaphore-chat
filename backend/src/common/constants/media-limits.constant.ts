/**
 * Limits on decoding untrusted media with ffprobe/ffmpeg.
 *
 * A small file can decode to gigabytes: a 2 MB 16000×16000 PNG takes ~2 GB
 * in ffprobe and ~2.3 GB in the thumbnail ffmpeg, over the backend's 1 GiB
 * container limit. Images over the pixel cap are refused at upload, every
 * decode passes the cap to FFmpeg as `-max_pixels`, and only a few decodes
 * run at once.
 */

/** Largest image (width × height) accepted and decoded: 50 megapixels. */
export const MEDIA_MAX_PIXELS = 50_000_000;

/**
 * Address-space limit of every ffprobe/ffmpeg process, in KiB (640 MiB),
 * which leaves the rest of the 1 GiB container to the backend. With one
 * thread, probing, stream copies, and the posters and thumbnails of usual
 * media up to the pixel cap need less; media that needs more (such as 8K
 * 10-bit video) is treated as unreadable.
 */
export const MEDIA_TOOL_MEMORY_LIMIT_KIB = 640 * 1024;

/**
 * Stack size of each thread of a run, in KiB. glibc otherwise reserves 8 MiB
 * of the address space for every thread.
 */
export const MEDIA_TOOL_STACK_KIB = 2 * 1024;

/** Threads each decoder, filter and encoder of a run may use. */
export const MEDIA_TOOL_THREADS = 1;

/** Most a run may print on stdout before it is killed. */
export const MEDIA_TOOL_MAX_OUTPUT_BYTES = 8 * 1024 * 1024;

/** Time limit of a probe that has no shorter one of its own. */
export const MEDIA_PROBE_MAX_MS = 30_000;

/**
 * ffprobe/ffmpeg processes on untrusted uploads that may run at once. A
 * decode at the pixel cap peaks at ~510 MB (16-bit RGBA PNG), so a second
 * one alongside the backend would pass the 1 GiB limit.
 *
 * A poster may run longer (up to 30 s) than others wait for the slot
 * (MEDIA_SLOT_WAIT_MS): an upload that gives up meanwhile is stored without
 * dimensions or a thumbnail, and a soundboard upload is told to try again.
 */
export const MEDIA_PROCESS_SLOTS = 1;

/**
 * How long a probe or thumbnail waits for a free slot before it is skipped
 * (the upload is then stored without dimensions or a thumbnail).
 */
export const MEDIA_SLOT_WAIT_MS = 10_000;

/**
 * Bytes read from the start of an image to find its dimensions. A JPEG's
 * frame header can follow EXIF, ICC and XMP segments; past this bound the
 * size counts as unknown and the `-max_pixels` cap still applies.
 */
export const IMAGE_HEADER_MAX_BYTES = 512 * 1024;

/**
 * Largest image file handed to ffprobe/ffmpeg, which read a whole image into
 * memory. A bigger one is stored without dimensions or a thumbnail.
 */
export const IMAGE_DECODE_MAX_BYTES = 50 * 1024 * 1024;
