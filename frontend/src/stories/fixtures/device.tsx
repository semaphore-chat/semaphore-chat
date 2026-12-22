/**
 * Renders a story as a browser on the given device, so what the app offers for it shows (utils/nativeApps):
 *
 *   export const Linux = onDevice(defineScreen(scenario, path), 'linux');
 *
 * The native app's offer is put away in every other story (SandboxShell): the review browser is a Linux desktop,
 * which would otherwise get it on every screen.
 */
import { useEffect, useState } from 'react';
import { NATIVE_NUDGE_DISMISS_KEY } from '../../data/nativeAppNudge';
import { NEW_DESIGN_BANNER_DISMISSED_KEY } from '../../shell/newDesignBanner';
import type { NativeAppPlatform } from '../../utils/nativeApps';
import { useDriver } from './edge/chat';
import type { LadleStoryComponent } from './screenStory';

/** `mac` has no native app. */
type Device = NativeAppPlatform | 'mac';

const DEVICES: Record<Device, { userAgent: string; platform: string }> = {
  windows: {
    userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36',
    platform: 'Win32',
  },
  linux: {
    userAgent: 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36',
    platform: 'Linux x86_64',
  },
  android: {
    userAgent: 'Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Mobile Safari/537.36',
    platform: 'Linux armv81',
  },
  mac: {
    userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36',
    platform: 'MacIntel',
  },
};

let showing = false;

/** Whether the story on screen is one that shows the native app's offer. */
export function showsNativeAppOffer(): boolean {
  return showing;
}

function apply(device: Device): void {
  showing = true;
  const { userAgent, platform } = DEVICES[device];
  Object.defineProperty(navigator, 'userAgent', { configurable: true, get: () => userAgent });
  Object.defineProperty(navigator, 'platform', { configurable: true, get: () => platform });
}

function restore(): void {
  showing = false;
  delete (navigator as unknown as Record<string, unknown>).userAgent;
  delete (navigator as unknown as Record<string, unknown>).platform;
}

/** As a browser that can install the web app: a `beforeinstallprompt` that never really prompts. */
export function withWebInstall(Story: LadleStoryComponent): LadleStoryComponent {
  const InstallStory: LadleStoryComponent = () => {
    useEffect(() => {
      const event = new Event('beforeinstallprompt', { cancelable: true });
      Object.assign(event, { prompt: () => Promise.resolve(), userChoice: new Promise(() => {}) });
      window.dispatchEvent(event);
      return () => void window.dispatchEvent(new Event('appinstalled'));
    }, []);
    return <Story />;
  };
  InstallStory.msw = Story.msw;
  InstallStory.path = Story.path;
  return InstallStory;
}

export function onDevice(
  Story: LadleStoryComponent,
  device: Device,
  { awaitOffer = false }: { awaitOffer?: boolean } = {},
): LadleStoryComponent {
  const DeviceStory: LadleStoryComponent = () => {
    // In place before the story's first render; the effect restores the browser when the story goes.
    useState(() => {
      apply(device);
      // The "new design" strip would hold the offer back.
      localStorage.setItem(NEW_DESIGN_BANNER_DISMISSED_KEY, 'true');
      localStorage.removeItem(NATIVE_NUDGE_DISMISS_KEY);
    });
    // The classic shell's offer shows only after a delay: the screenshot waits for it.
    useDriver([() => !awaitOffer || document.querySelector('[data-testid="native-app-offer"]') !== null]);
    useEffect(() => {
      apply(device);
      return () => {
        restore();
        localStorage.removeItem(NEW_DESIGN_BANNER_DISMISSED_KEY);
      };
    }, []);
    return <Story />;
  };
  DeviceStory.msw = Story.msw;
  DeviceStory.path = Story.path;
  return DeviceStory;
}
