type IosVideo = HTMLVideoElement & { webkitEnterFullscreen?: () => void };

/**
 * Shows a video full screen. An iPhone has no element full screen, only the video element's own player, which may
 * leave the picture paused when it closes.
 */
export function enterFullScreen(video: HTMLVideoElement): void {
  const ios = video as IosVideo;
  try {
    if (typeof video.requestFullscreen === 'function') {
      void video.requestFullscreen().catch(() => undefined);
    } else if (typeof ios.webkitEnterFullscreen === 'function') {
      video.addEventListener('webkitendfullscreen', () => void video.play()?.catch(() => undefined), { once: true });
      ios.webkitEnterFullscreen();
    }
  } catch {
    // Before the first frame the player refuses; the button can be pressed again.
  }
}
