/**
 * What the shell does to the page while it is shown (design §4): it presents the app's transient notice
 * as a kit toast (contexts/noticeChannel.ts) and paints the browser's `theme-color` with its ground. All
 * undone when it goes.
 */
import { useEffect, useRef } from 'react';
import { useKitPalette, useToasts, type ToastTone } from '../../../kit';
import {
  dismissNotice,
  useNotice,
  type NotificationSeverity,
} from '../../../contexts/noticeChannel';
import { useThemeColorOverride } from '../../../hooks/useThemeColorMeta';
import { useReplayClipJobs } from '../../../data/replayClipJobs';
import { useCodeSignInName } from '../../../data/codeSignInNotice';
import { NOTICE_OK, signedInAs } from '../../../data/deviceLinkWords';

/** The kit's toast has three tones: a warning reads as a plain notice, an error as danger. */
const TONE: Record<NotificationSeverity, ToastTone> = {
  success: 'positive',
  info: 'neutral',
  warning: 'neutral',
  error: 'danger',
};

/** How long a notice shows. */
export const NOTICE_SHOWN_MS = 3000;

/** The app's notice as a kit toast. Same text and severity: one toast (the latest wins). */
function useNoticePresenter(): void {
  const toasts = useToasts();
  const notice = useNotice();
  const latest = useRef(notice);
  latest.current = notice;
  const key = notice?.key ?? null;
  useEffect(() => {
    const shown = latest.current;
    if (shown === null) return undefined;
    const id = `notice:${shown.severity}:${shown.message}`;
    toasts.show({ id, message: shown.message, tone: TONE[shown.severity] });
    const timer = setTimeout(() => dismissNotice(shown.key), NOTICE_SHOWN_MS);
    return () => {
      clearTimeout(timer);
      toasts.dismiss(id);
    };
  }, [key, toasts]);
}

/** After signing in with a code: whose account this is. With an action it stays the kit's longest. */
export function useCodeSignInToast(): void {
  const toasts = useToasts();
  const name = useCodeSignInName();
  useEffect(() => {
    if (name === null) return;
    const action = { label: NOTICE_OK, onAction: () => {} };
    toasts.show({ id: 'code-sign-in', message: signedInAs(name), tone: 'positive', action });
  }, [name, toasts]);
}

export function ShellEffects(): null {
  const { frame } = useKitPalette();

  useNoticePresenter();
  useCodeSignInToast();
  // A clip asked for here is made in the background: its ready or failed notice, wherever you are by then.
  useReplayClipJobs();

  useThemeColorOverride(frame);

  return null;
}
