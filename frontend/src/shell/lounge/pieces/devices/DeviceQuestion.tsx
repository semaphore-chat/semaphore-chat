/**
 * "New sign-in. Is this you?" on whatever screen is open (#1576), and the two
 * notices about devices that can read the encrypted chats. Nothing at all
 * while the server has encrypted chats off.
 */
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type JSX,
  type KeyboardEvent,
} from 'react';
import { formatDistanceToNow } from 'date-fns';
import { useNavigate } from 'react-router-dom';
import { Alert, Button, Dialog, Icon, ListRow, Stack, Switch, Text, useToasts } from '../../../../kit';
import {
  atDeviceLimit,
  useE2eeSource,
  useE2eeView,
  type E2eeSnapshot,
  type E2eeWaiting,
} from '../../../../data/e2eeDevices';
import { SEE_DEVICES } from '../../../../data/chat/encryptionWords';
import * as words from '../../../../data/e2eeDeviceWords';
import { useSessions, type SessionInfo } from '../../../../data/sessions';
import { userSettingsPath } from '../../screens/settings/sections';
import { isModalOpen } from '../../../../utils/shortcuts';

/** A new question takes no press this long: it must not open under a finger that is already pressing. */
export const PRESS_GUARD_MS = 500;
/** How long an accepted answer may take to show before it counts as failed. */
const SETTLE_MS = 10_000;
/** How long the question waits for the device's name before it opens without one. */
export const NAME_WAIT_MS = 2_000;

/** Whether a dialog, a sheet or a menu is on the page: the question waits for it to go. Looks only while `asked`. */
function useModalOnPage(asked: boolean): boolean {
  const subscribe = useCallback(
    (changed: () => void) => {
      if (!asked) return () => {};
      const observer = new MutationObserver(changed);
      observer.observe(document.body, {
        childList: true,
        subtree: true,
        attributeFilter: ['class', 'aria-modal'],
      });
      return () => observer.disconnect();
    },
    [asked],
  );
  return useSyncExternalStore(
    subscribe,
    () =>
      asked &&
      (document.querySelector('[role="dialog"], [role="alertdialog"], [aria-modal="true"]') !== null || isModalOpen()),
  );
}

function subscribeVisibility(changed: () => void): () => void {
  document.addEventListener('visibilitychange', changed);
  return () => document.removeEventListener('visibilitychange', changed);
}

const useVisible = (): boolean => useSyncExternalStore(subscribeVisibility, () => document.visibilityState === 'visible');

function signedIn(session: SessionInfo | undefined): string | undefined {
  if (!session) return undefined;
  const at = new Date(session.createdAt);
  return Date.now() - at.getTime() < 60_000
    ? words.SIGNED_IN_NOW
    : words.signedInAgo(formatDistanceToNow(at, { addSuffix: true }));
}

interface Answering {
  what: 'yes' | 'no';
  /** The answer was taken; the device has to leave the waiting ones. */
  taken: boolean;
  /** No: a list read after it does not name the device. */
  unlisted?: boolean;
}

function Question({
  entry,
  view,
  session,
  declined,
  onClose,
  onGone,
  onTaken,
  onDeclined,
  onDenied,
  sessionEnded,
}: {
  /** As last seen, once it no longer waits. */
  entry: E2eeWaiting;
  view: E2eeSnapshot;
  session: SessionInfo | undefined;
  /** A no was taken for it before. */
  declined: boolean;
  /** Closed without an answer. */
  onClose: () => void;
  /** The device was signed out or answered elsewhere. */
  onGone: () => void;
  /** A yes went through. */
  onTaken: (name: string) => void;
  /** A no was taken; the session has still to end. */
  onDeclined: () => void;
  /** A no went through: that session is gone. */
  /** What "Signed out" says. */
  onDenied: (body: string) => void;
  /** Asks the server whether the device's session is gone. */
  sessionEnded: () => Promise<boolean>;
}): JSX.Element {
  const source = useE2eeSource();
  const [older, setOlder] = useState(true);
  const [answering, setAnswering] = useState<Answering | null>(declined ? { what: 'no', taken: true } : null);
  /** A no that is taken but not sent yet. */
  const [later, setLater] = useState(declined);
  const [error, setError] = useState<string | null>(null);
  const body = useRef<HTMLDivElement>(null);
  const name = session?.deviceName ?? words.NEW_DEVICE;
  const phone = /Android|iPhone|iPad|Phone|Mobile/i.test(name);

  // What is asked, and with which buttons. A press counts for the one it began on, once that has stood a moment.
  const asks = `${entry.consent}|${entry.ask}|${later}`;
  const [readyFor, setReadyFor] = useState<string | null>(null);
  const ready = readyFor === asks;
  useEffect(() => {
    const timer = setTimeout(() => setReadyFor(asks), PRESS_GUARD_MS);
    return () => clearTimeout(timer);
  }, [asks]);
  /** What the press now held began on; null if too early, undefined without one (assistive technology). */
  const began = useRef<string | null | undefined>(undefined);
  const pressBegins = () => {
    began.current = ready ? asks : null;
  };
  const keyDown = (event: KeyboardEvent) => {
    if (event.key !== 'Enter' && event.key !== ' ') return;
    // A held key presses nothing again
    if (event.repeat) event.preventDefault();
    else pressBegins();
  };
  const accepts = () => {
    const on = began.current;
    began.current = undefined;
    return ready && (on === undefined || on === asks);
  };

  const current = view.waiting.some((item) => item.id === entry.id);
  // While a tab takes over, nothing is known about who waits.
  const gone = !current && view.phase !== 'starting' && view.phase !== 'follower';
  const added = view.devices.some((device) => device.id === entry.id);

  useEffect(() => {
    if (!gone) return;
    if (answering?.what === 'yes' && (added || answering.taken)) onTaken(name);
    else if (added || answering === null) onGone();
    else if (answering.what === 'no' && answering.taken) {
      // Gone from the waiting ones is not yet signed out.
      let live = true;
      void sessionEnded().then((ended) => {
        if (live && ended) onDenied(answering.unlisted ? words.DENIED_BODY : words.DENIED_PLAIN);
      });
      return () => {
        live = false;
      };
    }
    // Again with each new snapshot, not with each render: the callbacks are new every time.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [gone, added, answering, view]);

  useEffect(() => {
    if (!answering?.taken) return;
    const wait = answering.what === 'no' && !navigator.onLine ? 0 : SETTLE_MS;
    const timer = setTimeout(() => {
      // A no that was taken will be carried out: that is no failure.
      if (answering.what === 'no') return setLater(true);
      setAnswering(null);
      setError(words.FAILED);
    }, wait);
    return () => clearTimeout(timer);
  }, [answering]);

  const answer = async (what: 'yes' | 'no') => {
    if (!accepts() || answering !== null) return;
    setAnswering({ what, taken: false });
    setError(null);
    const result = await (what === 'yes'
      ? source.yes(entry.id, entry.consent, older)
      : source.no(entry.id)
    ).catch(() => null);
    if (result?.type === 'none' || (what === 'no' && result?.type === 'unlisted')) {
      if (what === 'no') onDeclined();
      setAnswering({ what, taken: true, unlisted: result.type === 'unlisted' });
      return;
    }
    // Only the session could be ended
    if (what === 'no' && result?.type === 'session_only') {
      onDeclined();
      onDenied(words.DENIED_LISTED);
      return;
    }
    setAnswering(null);
    setError(
      result?.type === 'doubt' ? words.DOUBT : result?.type === 'pick_device_to_remove' ? words.FULL : words.FAILED,
    );
  };

  const offersYes = entry.ask === 'ask' && !later;
  const cannot = entry.ask !== 'full' ? words.DOUBT : atDeviceLimit(view) ? words.FULL : words.FAILED;
  return (
    // The dialog is drawn elsewhere on the page, but its presses pass through here.
    <div style={{ display: 'contents' }} onPointerDownCapture={pressBegins} onKeyDownCapture={keyDown}>
      <Dialog
        open
        onClose={onClose}
        title={words.QUESTION_TITLE}
        // Never on a control: what was being typed must answer and change nothing.
        initialFocus={body}
        actions={
          later ? (
            <Button variant="primary" aria-disabled={!ready} onClick={() => accepts() && onClose()}>
              {words.DONE}
            </Button>
          ) : (
            <>
              <Button
                variant="soft"
                loading={answering?.what === 'no'}
                aria-disabled={!ready || answering !== null}
                onClick={() => void answer('no')}
              >
                {words.NO_BUTTON}
              </Button>
              {offersYes && (
                <Button
                  variant="primary"
                  loading={answering?.what === 'yes'}
                  aria-disabled={!ready || answering !== null}
                  onClick={() => void answer('yes')}
                >
                  {words.YES_BUTTON}
                </Button>
              )}
            </>
          )
        }
      >
        {/* Takes the focus so that no button has it; not a control, so it draws no ring. */}
        <div ref={body} tabIndex={-1} style={{ outline: 'none' }}>
          <Stack gap="md">
            <ListRow
              wrap
              size="lg"
              leading={<Icon name={phone ? 'Smartphone' : 'Laptop'} size="lg" />}
              primary={name}
              secondary={signedIn(session)}
            />
            {offersYes && (
              <>
                <Switch
                  checked={older}
                  onChange={(next) => accepts() && setOlder(next)}
                  label={words.OLDER_LABEL}
                  description={words.OLDER_HINT}
                  disabled={answering !== null}
                />
                <Alert severity="warning" announce={false}>
                  {words.YES_WARNING}
                </Alert>
              </>
            )}
            {later ? (
              <Alert severity="info">{words.SIGNED_OUT_LATER}</Alert>
            ) : (
              !offersYes && (
                <Alert severity="warning" announce={false}>
                  {cannot}
                </Alert>
              )
            )}
            {error !== null && <Alert severity="danger">{error}</Alert>}
          </Stack>
        </div>
      </Dialog>
    </div>
  );
}

function Questions(): JSX.Element {
  const source = useE2eeSource();
  const { memory } = source;
  const view = useE2eeView();
  useSyncExternalStore(memory.subscribe, memory.getVersion);
  const toasts = useToasts();
  const [open, setOpen] = useState<E2eeWaiting | null>(null);
  /** What "Signed out" says, while it is shown. */
  const [denied, setDenied] = useState<string | null>(null);

  const tells = view.tells.flatMap((tell) =>
    tell.what.type === 'device_added' && tell.what.by !== view.deviceId
      ? [{ id: tell.id, device: tell.what.device }]
      : [],
  );
  const needed = [
    ...view.waiting.map((entry) => entry.sessionId),
    ...tells.map((tell) => view.devices.find((device) => device.id === tell.device)?.sessionId ?? null),
  ].filter((id): id is string => id !== null);
  const { sessions, loading, refetch, fetchNow } = useSessions({ enabled: needed.length > 0 });
  const sessionOf = (id: string | null | undefined) => sessions.find((session) => session.id === id);

  // A sign-in newer than the list of sessions: ask once more for each.
  const looked = useRef(new Set<string>());
  const missing = loading ? '' : needed.filter((id) => !sessionOf(id)).join(' ');
  useEffect(() => {
    const fresh = missing.split(' ').filter((id) => id !== '' && !looked.current.has(id));
    if (fresh.length === 0) return;
    for (const id of fresh) looked.current.add(id);
    refetch();
  }, [missing, refetch]);

  const navigate = useNavigate();
  const visible = useVisible();
  const wanted = memory.wanted();
  const next =
    view.waiting.find((entry) => entry.id === wanted) ?? view.waiting.find((entry) => !memory.isClosed(entry));
  // The name should be there first, or the question would open as "A new device" and then change.
  const nameKnown = next !== undefined && (next.sessionId === null || sessionOf(next.sessionId) !== undefined);
  const [nameless, setNameless] = useState<string | null>(null);
  const unnamed = next !== undefined && !nameKnown ? next.id : null;
  useEffect(() => {
    if (unnamed === null) return;
    const timer = setTimeout(() => setNameless(unnamed), NAME_WAIT_MS);
    return () => clearTimeout(timer);
  }, [unnamed]);
  const named = next !== undefined && (nameKnown || nameless === next.id);
  const asked = open === null && denied === null && named;
  const modal = useModalOnPage(asked);
  useEffect(() => {
    if (asked && !modal) setOpen(next);
  }, [asked, modal, next]);

  const current = open && view.waiting.find((entry) => entry.id === open.id);
  const close = () => {
    if (open) memory.close(current ?? open);
    setOpen(null);
  };

  useEffect(() => {
    for (const [id, name] of memory.yes) {
      if (view.devices.some((device) => device.id === id)) {
        memory.yes.delete(id);
        toasts.show({ id: `e2ee-ready-${id}`, tone: 'positive', message: words.isReady(name) });
      }
    }
  });

  // Only a tab that can be seen shows a notice, and only that one dismisses it.
  useEffect(() => {
    if (loading || !visible) return;
    for (const tell of tells) {
      const key = `${view.deviceId}:${tell.id}`;
      if (memory.shown.has(key)) continue;
      const device = view.devices.find((item) => item.id === tell.device);
      const id = `e2ee-added-${tell.id}`;
      if (device?.role === 'recovery') {
        // Stays until it is closed: someone else may have made it
        toasts.show({
          id,
          tone: 'danger',
          message: words.RECOVERY_ADDED,
          action: { label: SEE_DEVICES, onAction: () => void navigate(userSettingsPath('sessions')) },
        });
      } else if (device) {
        toasts.show({ id, message: words.canReadNow(sessionOf(device.sessionId)?.deviceName ?? words.NEW_DEVICE) });
      }
      memory.shown.add(key);
      void source.dismiss(tell.id);
    }
  });

  return (
    <>
      {open && (
        <Question
          key={open.id}
          entry={current ?? open}
          view={view}
          session={sessionOf((current ?? open).sessionId)}
          declined={memory.declined(current ?? open)}
          onClose={close}
          onGone={() => setOpen(null)}
          onTaken={(name) => {
            memory.yes.set(open.id, name);
            setOpen(null);
          }}
          onDeclined={() => memory.decline(current ?? open)}
          onDenied={(body) => {
            setOpen(null);
            setDenied(body);
          }}
          sessionEnded={async () => {
            const id = (current ?? open).sessionId;
            if (id === null) return true;
            const list = await fetchNow();
            return list !== null && list.every((session) => session.id !== id);
          }}
        />
      )}
      {denied !== null && (
        <Dialog
          open
          onClose={() => setDenied(null)}
          title={words.DENIED_TITLE}
          actions={<Button onClick={() => setDenied(null)}>{words.DONE}</Button>}
        >
          <Text as="p">{denied}</Text>
        </Dialog>
      )}
    </>
  );
}

export function DeviceQuestionHost(): JSX.Element | null {
  return useE2eeView().phase === 'off' ? null : <Questions />;
}
