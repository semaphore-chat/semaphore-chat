/**
 * Settings > Sessions (`useSessions`): every device signed in, this one
 * marked, a sign-out per other device, and "Sign out of all other devices" after a question (Discord's "Log out of all
 * known devices"). Results are toasts.
 */
import { useEffect, useRef, useState, type JSX } from 'react';
import { formatDistanceToNow } from 'date-fns';
import { Alert, Button, IconButton, ListRow, Pill, Stack, Text, useConfirmDestructive, useToasts } from '../../../../kit';
import { useSessions, type SessionInfo } from '../../../../data/sessions';
import { useShowCode } from '../../../../data/deviceLink';
import { otherAppDevices, useE2eeSource, useE2eeView, type E2eeSnapshot } from '../../../../data/e2eeDevices';
import * as words from '../../../../data/e2eeDeviceWords';
import { useCanStartOver, useStartOver } from '../../../../data/startOver';
import { StartOverDialog } from '../../pieces/devices/StartOverDialog';
import { logger } from '../../../../utils/logger';
import { SectionHeading, SectionSkeleton, SettingsGroup } from './parts';
import { ShowCodeDialog, ShowCodeRow } from './ShowCode';
import { SignInMethods } from './SignInMethods';

function lastActive(session: SessionInfo): string {
  const when = `Active ${formatDistanceToNow(new Date(session.lastUsedAt), { addSuffix: true })}`;
  return session.ipAddress ? `${when} · ${session.ipAddress}` : when;
}

/**
 * The recovery key on my list, with its removal, or where to make one. It stays
 * mounted as the key comes and goes, so a question that is open survives that.
 */
function RecoveryKey({ view }: { view: E2eeSnapshot }): JSX.Element {
  const source = useE2eeSource();
  const key = view.devices.find((device) => device.role === 'recovery');
  /** The key the question is about: one that replaces it meanwhile is not removed. */
  const asked = useRef('');
  const remove = useConfirmDestructive({
    title: words.RECOVERY_KEY,
    description: words.RECOVERY_REMOVE_ASK,
    confirmLabel: words.REMOVE,
    run: async () => {
      const answer = await source.remove([asked.current]);
      if (answer?.type !== 'done') throw new Error('The recovery key is still on the list');
    },
    errorMessage: () => words.FAILED,
  });
  return (
    <>
      {key ? (
        <Stack direction="row" gap="sm" wrap>
          <Text as="p">{words.HAVE_RECOVERY_KEY}</Text>
          <Button
            size="sm"
            variant="soft"
            aria-label={words.REMOVE_RECOVERY_KEY}
            loading={key.removing}
            onClick={() => {
              asked.current = key.id;
              remove.request();
            }}
          >
            {words.REMOVE}
          </Button>
        </Stack>
      ) : (
        <Text as="p" variant="meta" tone="secondary">
          {words.RECOVERY_IN_APPS}
        </Text>
      )}
      {remove.dialog}
    </>
  );
}

/** What this browser says about its own encrypted chats, under "This device". Nothing while they are off. */
function ThisBrowser({ view }: { view: E2eeSnapshot }): JSX.Element | null {
  const startOver = useStartOver();
  const canStartOver = useCanStartOver();
  if (canStartOver || startOver.view.step !== 'closed')
    return (
      <Stack gap="sm">
        {view.phase === 'waiting' && (
          <Alert severity="info" announce={false}>
            {words.THIS_WAITS}
          </Alert>
        )}
        <Stack direction="row" gap="xs">
          <Button variant="soft" onClick={startOver.open}>
            {words.NO_DEVICES}
          </Button>
        </Stack>
        <StartOverDialog startOver={startOver} />
      </Stack>
    );
  if (view.phase === 'listed') return <RecoveryKey view={view} />;
  if (view.phase !== 'stopped' && view.phase !== 'unreadable') return null;
  if (view.why === 'too_new')
    return (
      <Alert
        severity="warning"
        announce={false}
        action={{ label: words.RELOAD, onClick: () => window.location.reload() }}
      >
        {words.UPDATE_APP}
      </Alert>
    );
  const sentence = {
    started_over: words.STARTED_OVER,
    removed: words.REMOVED,
    no_web_locks: words.TOO_OLD_BROWSER,
    damaged: words.CANT_OPEN,
    unreadable: words.CANT_OPEN,
    forked: words.DISAGREE,
  }[view.why ?? 'unreadable'];
  return (
    <Alert severity="warning" announce={false}>
      {sentence}
    </Alert>
  );
}

/** A row's end: the sign-out button, after "Answer" when there is a question. */
function withAnswer(answer: JSX.Element | undefined, signOut: JSX.Element): JSX.Element {
  if (!answer) return signOut;
  return (
    <Stack direction="row" gap="xs">
      {answer}
      {signOut}
    </Stack>
  );
}

export function SessionsSection(): JSX.Element {
  const view = useE2eeView();
  const source = useE2eeSource();
  const { memory } = source;
  const { sessions, otherCount, loading, error, retrying, refetch, revoke, revokeOthers } = useSessions();
  const toasts = useToasts();
  const code = useShowCode();
  // A device that just signed in, or may have, belongs in the list.
  const codeStep = code.view.step;
  useEffect(() => {
    if (codeStep === 'done' || codeStep === 'couldNotTell') refetch();
    // `refetch` is a new function every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [codeStep]);
  const codeDialog = <ShowCodeDialog code={code} onSeeDevices={refetch} />;
  const [revoking, setRevoking] = useState<string | null>(null);
  const others = useConfirmDestructive({
    title: 'Sign out of all other devices?',
    description: `This signs you out of ${otherCount} other ${otherCount === 1 ? 'device' : 'devices'}. You stay signed in here.`,
    confirmLabel: 'Sign out others',
    run: async () => {
      // Off the list first, then the server ends their sessions, whether or not the list could be changed.
      const devices = view.phase === 'off' ? [] : otherAppDevices(view).map((device) => device.id);
      const answer = devices.length > 0 ? await source.remove(devices).catch(() => null) : null;
      const message = await revokeOthers();
      if (devices.length > 0 && answer?.type !== 'done')
        toasts.show({ id: 'sessions', tone: 'danger', message: words.SIGNED_OUT_SOME_LISTED });
      else toasts.show({ id: 'sessions', tone: 'positive', message });
    },
    errorMessage: () => "Couldn't sign out the other devices. Try again.",
  });

  const devicesElsewhere = view.phase === 'off' ? [] : otherAppDevices(view);
  const [removing, setRemoving] = useState<string | null>(null);
  const removeDevice = async (id: string) => {
    setRemoving(id);
    const answer = await source.remove([id]).catch(() => null);
    setRemoving(null);
    const done = answer?.type === 'done';
    toasts.show({ id: 'sessions', tone: done ? 'positive' : 'danger', message: done ? words.removedDevice : words.FAILED });
  };

  const signOut = async (session: SessionInfo) => {
    setRevoking(session.id);
    try {
      const device = devicesElsewhere.find((item) => item.sessionId === session.id);
      // Off the list first, then the server ends its session. Where the list can't be changed, the session
      // ends all the same, and the person hears that the device is still on it.
      const answer = device ? await source.remove([device.id]).catch(() => null) : null;
      if (answer?.type === 'done' || answer?.type === 'session_only') refetch();
      else await revoke(session.id);
      if (device && answer?.type !== 'done')
        toasts.show({ id: 'sessions', tone: 'danger', message: words.signedOutStillListed(session.deviceName) });
      else toasts.show({ id: 'sessions', tone: 'positive', message: `Signed out of ${session.deviceName}` });
    } catch (err) {
      logger.error('Failed to revoke session:', err);
      toasts.show({ id: 'sessions', tone: 'danger', message: `Couldn't sign out of ${session.deviceName}. Try again.` });
    } finally {
      setRevoking(null);
    }
  };

  const description = 'Every device signed in to your account. Sign out of any you do not recognize.';
  if (loading || retrying)
    return (
      <>
        <SectionSkeleton title="Sessions" label="Loading sessions" rows={3} />
        {codeDialog}
      </>
    );
  if (error)
    return (
      <Stack gap="lg">
        <SectionHeading title="Sessions" description={description} />
        <Alert severity="danger" action={{ label: 'Try again', onClick: refetch }}>
          Couldn&apos;t load your sessions.
        </Alert>
        {codeDialog}
      </Stack>
    );

  const current = sessions.filter((session) => session.isCurrent);
  const rest = sessions.filter((session) => !session.isCurrent);
  // Listed, and no session of it is left to sign out.
  const signedOut = devicesElsewhere.filter((device) => !sessions.some((session) => session.id === device.sessionId));
  const sendOlder = (id: string, name: string, sending: boolean) =>
    view.phase === 'listed' && (
      <Stack direction="row" gap="xs">
        <Button
          size="sm"
          variant="soft"
          aria-disabled={sending}
          aria-label={sending ? words.sendingOlderTo(name) : words.sendOlderTo(name)}
          onClick={() => !sending && void source.sendHistory(id)}
        >
          {sending ? words.SENDING_OLDER : words.SEND_OLDER}
        </Button>
      </Stack>
    );
  return (
    <Stack gap="lg">
      <SectionHeading title="Sessions" description={description} />
      <SignInMethods />
      <ShowCodeRow code={code} />
      <SettingsGroup title="This device">
        {current.map((session) => (
          <ListRow
            key={session.id}
            wrap
            primary={session.deviceName}
            secondary={
              view.phase === 'listed' ? `${lastActive(session)} · ${words.CAN_READ}` : lastActive(session)
            }
            trailing={<Pill tone="accent">This device</Pill>}
            trailingLabel="this device"
          />
        ))}
        <ThisBrowser view={view} />
      </SettingsGroup>
      <SettingsGroup title="Other devices">
        {rest.length === 0 && signedOut.length === 0 ? (
          <Text tone="secondary">You are not signed in anywhere else.</Text>
        ) : (
          <Stack gap="xs">
            {rest.map((session) => {
              const waiting = view.waiting.find((item) => item.sessionId === session.id);
              const reads = view.devices.some((device) => device.role === 'app' && device.sessionId === session.id);
              const device = devicesElsewhere.find((item) => item.sessionId === session.id);
              return (
                <Stack key={session.id} gap="xs">
                <ListRow
                  wrap
                  primary={session.deviceName}
                  secondary={[waiting && words.ROW_ASK, lastActive(session), reads && words.CAN_READ]
                    .filter(Boolean)
                    .join(' · ')}
                  trailing={withAnswer(
                    waiting && (
                      <Button
                        size="sm"
                        aria-label={words.answerFor(session.deviceName)}
                        onClick={() => memory.ask(waiting.id)}
                      >
                        {words.ANSWER}
                      </Button>
                    ),
                    <IconButton
                      icon="LogOut"
                      label={`Sign out of ${session.deviceName}`}
                      variant="ghost"
                      loading={revoking === session.id}
                      disabled={revoking !== null && revoking !== session.id}
                      onClick={() => void signOut(session)}
                    />,
                  )}
                />
                  {device && sendOlder(device.id, session.deviceName, device.sendingHistory)}
                </Stack>
              );
            })}
            {signedOut.map((device) => (
              <Stack key={device.id} gap="xs">
                <ListRow
                  wrap
                  primary={words.SIGNED_OUT_DEVICE}
                  secondary={words.CAN_READ}
                  trailing={
                    <IconButton
                      icon="Trash2"
                      label={`${words.REMOVE} ${words.SIGNED_OUT_DEVICE}`}
                      variant="ghost"
                      loading={removing === device.id || device.removing}
                      onClick={() => void removeDevice(device.id)}
                    />
                  }
                />
                {sendOlder(device.id, words.SIGNED_OUT_DEVICE, device.sendingHistory)}
              </Stack>
            ))}
          </Stack>
        )}
      </SettingsGroup>
      {otherCount > 0 && (
        <Stack gap="sm" direction="row" wrap>
          <Button variant="danger" onClick={others.request}>
            Sign out of all other devices
          </Button>
        </Stack>
      )}
      {others.dialog}
      {codeDialog}
    </Stack>
  );
}
