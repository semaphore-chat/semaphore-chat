/**
 * Settings > Sessions (`useSessions`): every device signed in, this one
 * marked, a sign-out per other device, and "Sign out of all other devices" after a question (Discord's "Log out of all
 * known devices"). Results are toasts.
 */
import { useEffect, useState, type JSX } from 'react';
import { formatDistanceToNow } from 'date-fns';
import { Alert, Button, IconButton, ListRow, Pill, Stack, Text, useConfirmDestructive, useToasts } from '../../../../kit';
import { useSessions, type SessionInfo } from '../../../../data/sessions';
import { useShowCode } from '../../../../data/deviceLink';
import { useE2eeSource, useE2eeView, type E2eeSnapshot } from '../../../../data/e2eeDevices';
import * as words from '../../../../data/e2eeDeviceWords';
import { logger } from '../../../../utils/logger';
import { SectionHeading, SectionSkeleton, SettingsGroup } from './parts';
import { ShowCodeDialog, ShowCodeRow } from './ShowCode';
import { SignInMethods } from './SignInMethods';

function lastActive(session: SessionInfo): string {
  const when = `Active ${formatDistanceToNow(new Date(session.lastUsedAt), { addSuffix: true })}`;
  return session.ipAddress ? `${when} · ${session.ipAddress}` : when;
}

/** What this browser says about its own encrypted chats, under "This device". Nothing while they are off. */
function ThisBrowser({ view }: { view: E2eeSnapshot }): JSX.Element | null {
  if (view.phase === 'waiting')
    return (
      <Alert severity="info" announce={false}>
        {words.THIS_WAITS}
      </Alert>
    );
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
  const { memory } = useE2eeSource();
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
      const message = await revokeOthers();
      toasts.show({ id: 'sessions', tone: 'positive', message });
    },
    errorMessage: () => "Couldn't sign out the other devices. Try again.",
  });

  const signOut = async (session: SessionInfo) => {
    setRevoking(session.id);
    try {
      await revoke(session.id);
      toasts.show({ id: 'sessions', tone: 'positive', message: `Signed out of ${session.deviceName}` });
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
        {rest.length === 0 ? (
          <Text tone="secondary">You are not signed in anywhere else.</Text>
        ) : (
          <Stack gap="xs">
            {rest.map((session) => {
              const waiting = view.waiting.find((item) => item.sessionId === session.id);
              const reads = view.devices.some((device) => device.role === 'app' && device.sessionId === session.id);
              return (
                <ListRow
                  key={session.id}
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
              );
            })}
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
