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
import type { NativeAppPlatform } from '../../utils/nativeApps';
import type { LadleStoryComponent } from './screenStory';

/** `mac` has no native app. */
type Device = NativeAppPlatform | 'mac' | 'iphone';

const DEVICES: Record<Device, { userAgent: string; platform: string }> = {
  iphone: {
    userAgent: 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1',
    platform: 'iPhone',
  },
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
): LadleStoryComponent {
  const DeviceStory: LadleStoryComponent = () => {
    // In place before the story's first render; the effect restores the browser when the story goes.
    useState(() => {
      apply(device);
      localStorage.removeItem(NATIVE_NUDGE_DISMISS_KEY);
    });
    useEffect(() => {
      apply(device);
      return restore;
    }, []);
    return <Story />;
  };
  DeviceStory.msw = Story.msw;
  DeviceStory.path = Story.path;
  return DeviceStory;
}

/** As the app on an iPhone's Home Screen (`navigator.standalone`). */
export function onHomeScreen(Story: LadleStoryComponent): LadleStoryComponent {
  const HomeScreenStory: LadleStoryComponent = () => {
    useState(() => Object.defineProperty(navigator, 'standalone', { configurable: true, get: () => true }));
    useEffect(() => () => void delete (navigator as unknown as Record<string, unknown>).standalone, []);
    return <Story />;
  };
  HomeScreenStory.msw = Story.msw;
  HomeScreenStory.path = Story.path;
  return HomeScreenStory;
}
