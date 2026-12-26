type IosVideo = HTMLVideoElement & { webkitEnterFullscreen?: () => void };

/**
 * Shows a video full screen, and has it play on afterwards: the full screen player can pause it, and the tile has
 * no play button. An iPhone has no element full screen, only the video element's own player.
 */
export function enterFullScreen(video: HTMLVideoElement): void {
  const ios = video as IosVideo;
  const resume = () => void video.play()?.catch(() => undefined);
  const onChange = () => {
    // The event of entering it, too.
    if (document.fullscreenElement === video) return;
    document.removeEventListener('fullscreenchange', onChange);
    resume();
  };
  try {
    if (typeof video.requestFullscreen === 'function') {
      document.addEventListener('fullscreenchange', onChange);
      void video.requestFullscreen().catch(() => document.removeEventListener('fullscreenchange', onChange));
    } else if (typeof ios.webkitEnterFullscreen === 'function') {
      video.addEventListener('webkitendfullscreen', resume, { once: true });
      ios.webkitEnterFullscreen();
    }
  } catch {
    // Before the first frame the player refuses; the button can be pressed again.
  }
}
