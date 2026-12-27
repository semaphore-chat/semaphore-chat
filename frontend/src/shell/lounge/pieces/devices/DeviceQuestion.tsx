/**
 * "New sign-in. Is this you?" on whatever screen is open (#1576), and the two
 * notices about devices that can read the encrypted chats. Nothing at all
 * while the server has encrypted chats off.
 */
import { useCallback, useEffect, useRef, useState, useSyncExternalStore, type JSX } from 'react';
import { formatDistanceToNow } from 'date-fns';
import { Alert, Button, Dialog, Icon, ListRow, Stack, Switch, Text, useToasts } from '../../../../kit';
import { useE2eeSource, useE2eeView, type E2eeWaiting } from '../../../../data/e2eeDevices';
import * as words from '../../../../data/e2eeDeviceWords';
import { useSessions, type SessionInfo } from '../../../../data/sessions';

/** A new question takes no press this long: it must not open under a finger that is already pressing. */
export const PRESS_GUARD_MS = 500;
/** How long an accepted answer may take to show before it counts as failed. */
const SETTLE_MS = 10_000;

/** Whether a dialog or a sheet is on the page: the question waits for it to go. Looks only while `asked`. */
function useModalOnPage(asked: boolean): boolean {
  const subscribe = useCallback(
    (changed: () => void) => {
      if (!asked) return () => {};
      const observer = new MutationObserver(changed);
      observer.observe(document.body, { childList: true, subtree: true });
      return () => observer.disconnect();
    },
    [asked],
  );
  return useSyncExternalStore(
    subscribe,
    () => asked && document.querySelector('[role="dialog"], [role="alertdialog"], [aria-modal="true"]') !== null,
  );
}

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
}

function Question({
  entry,
  session,
  onClose,
  onGone,
  onTaken,
  onDenied,
  gone,
}: {
  /** As last seen, when `gone`. */
  entry: E2eeWaiting;
  session: SessionInfo | undefined;
  gone: boolean;
  /** Closed without an answer. */
  onClose: () => void;
  /** The device was signed out or answered elsewhere. */
  onGone: () => void;
  /** A yes went through. */
  onTaken: (name: string) => void;
  /** A no went through. */
  onDenied: () => void;
}): JSX.Element {
  const source = useE2eeSource();
  const [older, setOlder] = useState(true);
  const [ready, setReady] = useState(false);
  const [answering, setAnswering] = useState<Answering | null>(null);
  const [error, setError] = useState<string | null>(null);
  const olderSwitch = useRef<HTMLButtonElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const name = session?.deviceName ?? words.NEW_DEVICE;
  const phone = /Android|iPhone|iPad|Phone|Mobile/i.test(name);

  useEffect(() => {
    const timer = setTimeout(() => setReady(true), PRESS_GUARD_MS);
    return () => clearTimeout(timer);
  }, []);

  useEffect(() => {
    if (!gone) return;
    if (answering === null) onGone();
    else if (!answering.taken) return;
    else if (answering.what === 'no') onDenied();
    else onTaken(name);
  }, [gone, answering, name, onGone, onDenied, onTaken]);

  useEffect(() => {
    if (gone || !answering?.taken) return;
    const timer = setTimeout(() => {
      setAnswering(null);
      setError(words.FAILED);
    }, SETTLE_MS);
    return () => clearTimeout(timer);
  }, [gone, answering]);

  const answer = async (what: 'yes' | 'no') => {
    if (!ready || answering !== null) return;
    setAnswering({ what, taken: false });
    setError(null);
    const result = await (what === 'yes'
      ? source.yes(entry.id, entry.consent, older)
      : source.no(entry.id)
    ).catch(() => null);
    if (result?.type === 'none') {
      setAnswering({ what, taken: true });
      return;
    }
    setAnswering(null);
    setError(
      result?.type === 'doubt'
        ? words.DOUBT
        : result?.type === 'list_full' || result?.type === 'pick_device_to_remove'
          ? words.FULL
          : words.FAILED,
    );
  };

  const offersYes = entry.ask === 'ask';
  return (
    <Dialog
      open
      onClose={onClose}
      title={words.QUESTION_TITLE}
      // Not on a button: an Enter meant for what was being typed must answer nothing.
      initialFocus={offersYes ? olderSwitch : body}
      actions={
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
          {offersYes ? (
            <>
              <Switch
                ref={olderSwitch}
                checked={older}
                onChange={setOlder}
                label={words.OLDER_LABEL}
                description={words.OLDER_HINT}
                disabled={answering !== null}
              />
              <Alert severity="warning" announce={false}>
                {words.YES_WARNING}
              </Alert>
            </>
          ) : (
            <Alert severity="warning" announce={false}>
              {entry.ask === 'full' ? words.FULL : words.DOUBT}
            </Alert>
          )}
          {error !== null && <Alert severity="danger">{error}</Alert>}
        </Stack>
      </div>
    </Dialog>
  );
}

function Questions(): JSX.Element {
  const source = useE2eeSource();
  const { memory } = source;
  const view = useE2eeView();
  useSyncExternalStore(memory.subscribe, memory.getVersion);
  const toasts = useToasts();
  const [open, setOpen] = useState<E2eeWaiting | null>(null);
  const [denied, setDenied] = useState(false);

  const tells = view.tells.flatMap((tell) =>
    tell.what.type === 'device_added' && tell.what.by !== view.deviceId
      ? [{ id: tell.id, device: tell.what.device }]
      : [],
  );
  const needed = [
    ...view.waiting.map((entry) => entry.sessionId),
    ...tells.map((tell) => view.devices.find((device) => device.id === tell.device)?.sessionId ?? null),
  ].filter((id): id is string => id !== null);
  const { sessions, loading, refetch } = useSessions({ enabled: needed.length > 0 });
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

  const wanted = memory.wanted();
  const next =
    view.waiting.find((entry) => entry.id === wanted) ?? view.waiting.find((entry) => !memory.isClosed(entry.id));
  // The name has to be there first, or the question would open as "A new device" and then change.
  const named = next !== undefined && !(loading && next.sessionId !== null);
  const asked = open === null && !denied && named;
  const modal = useModalOnPage(asked);
  useEffect(() => {
    if (asked && !modal) setOpen(next);
  }, [asked, modal, next]);

  const current = open && view.waiting.find((entry) => entry.id === open.id);
  const close = () => {
    if (open) memory.close(open.id);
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

  useEffect(() => {
    if (loading) return;
    for (const tell of tells) {
      if (memory.shown.has(tell.id)) continue;
      const device = view.devices.find((item) => item.id === tell.device);
      if (device) {
        const name = sessionOf(device.sessionId)?.deviceName ?? words.NEW_DEVICE;
        toasts.show({ id: `e2ee-added-${tell.id}`, message: words.canReadNow(name) });
      }
      memory.shown.add(tell.id);
      void source.dismiss(tell.id);
    }
  });

  return (
    <>
      {open && (
        <Question
          key={open.id}
          entry={current ?? open}
          gone={!current}
          session={sessionOf((current ?? open).sessionId)}
          onClose={close}
          onGone={() => setOpen(null)}
          onTaken={(name) => {
            memory.yes.set(open.id, name);
            setOpen(null);
          }}
          onDenied={() => {
            setOpen(null);
            setDenied(true);
          }}
        />
      )}
      {denied && (
        <Dialog
          open
          onClose={() => setDenied(false)}
          title={words.DENIED_TITLE}
          actions={<Button onClick={() => setDenied(false)}>{words.DONE}</Button>}
        >
          <Text as="p">{words.DENIED_BODY}</Text>
        </Dialog>
      )}
    </>
  );
}

export function DeviceQuestionHost(): JSX.Element | null {
  return useE2eeView().phase === 'off' ? null : <Questions />;
}
