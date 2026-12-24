/**
 * What the banner row shows, and which of it fits (review I7). Pure: the signed-in shell fills it
 * (useShellBannersModel), the sign-in screens fill the browser part (auth/AuthBanners). The view
 * (ShellBanners) takes the model as closed props, so stories render every state without a store.
 */
import type { WidthRange } from '../../../kit';
import type { NativeMoveNotice } from '../../../data/nativeMove';

/** Why the app cannot talk to the server: the browser has no network, the server cannot be reached, or the first connect is slow. */
export type ConnectionProblem = 'offline' | 'unreachable' | 'connecting';

export interface ShellBannersModel {
  /** A direct-message call ringing. */
  incomingCall: { callerName: string; groupName: string; onJoin(): void; onDecline(): void } | null;
  connection: ConnectionProblem | null;
  /** A desktop app signed in to the account. */
  signIn: { message: string; onDismiss(): void } | null;
  /** The desktop app's update, while there is one to tell about. */
  update:
    | { state: 'downloading'; progress: number }
    | { state: 'ready'; version: string | null; onRestart(): void }
    | { state: 'error'; onDismiss(): void }
    | null;
  /** A new web version is waiting (the service worker); never during a call. */
  webUpdate: { onReload(): void; held?: boolean } | null;
  /** The offer to install the app; on iOS the manual steps instead of Install. */
  install: { ios: boolean; onInstall(): void; onDismiss(): void } | null;
  /** The offer of the native app (data/nativeAppNudge); it only shows alone. */
  nativeApp: {
    title: string;
    text: string;
    onDownload(): void;
    otherPackages?: { label: string; onOpen(): void };
    onDismiss(): void;
  } | null;
  /** The desktop app's notice of the native app (data/nativeMove); it only shows alone. */
  nativeMove: NativeMoveNotice | null;
}

export const NO_BANNERS: ShellBannersModel = {
  incomingCall: null,
  connection: null,
  signIn: null,
  update: null,
  webUpdate: null,
  install: null,
  nativeApp: null,
  nativeMove: null,
};

/** One banner of the row, most urgent first (the order of this list). */
export type BannerKind =
  | 'incomingCall'
  | 'connection'
  | 'signIn'
  | 'updateError'
  | 'updateReady'
  | 'webUpdate'
  | 'install'
  | 'nativeApp'
  | 'nativeMove'
  | 'downloading';

/** Quiet notes: shown only when nothing else is. */
const QUIET: ReadonlySet<BannerKind> = new Set(['install', 'nativeApp', 'nativeMove', 'downloading']);

/**
 * Most banners at once: two below wide (a phone, a tablet), three at wide; one on a phone while the on-screen
 * keyboard is up (the frame is short then: the call bar and the composer need the room).
 */
export function bannerCap(range: WidthRange, keyboard = false): number {
  if (keyboard && range === 'phone') return 1;
  return range === 'wide' ? 3 : 2;
}

/**
 * The banners that show, in order (the rule in design/guide/layouts.md, "The banner row"): by priority,
 * at most `bannerCap(range)`; the quiet ones (install offer, download progress) only when nothing else
 * shows; the web update's Reload waits while offline (it would fail). What does not fit stays pending
 * and shows when a higher one goes.
 */
export function visibleBanners(model: ShellBannersModel, range: WidthRange, keyboard = false): BannerKind[] {
  const present = presentBanners(model);
  const loud = present.filter((kind) => !QUIET.has(kind));
  return (loud.length > 0 ? loud : present).slice(0, bannerCap(range, keyboard));
}

/** Every banner the model holds, by priority, before the cap. */
export function presentBanners(model: ShellBannersModel): BannerKind[] {
  const present: BannerKind[] = [];
  if (model.incomingCall) present.push('incomingCall');
  if (model.connection) present.push('connection');
  if (model.signIn) present.push('signIn');
  if (model.update?.state === 'error') present.push('updateError');
  if (model.update?.state === 'ready') present.push('updateReady');
  if (model.webUpdate && model.connection !== 'offline') present.push('webUpdate');
  if (model.install) present.push('install');
  if (model.update?.state === 'downloading') present.push('downloading');
  // Never stacked with another banner.
  if (model.nativeApp && present.length === 0) present.push('nativeApp');
  if (model.nativeMove && present.length === 0) present.push('nativeMove');
  return present;
}
