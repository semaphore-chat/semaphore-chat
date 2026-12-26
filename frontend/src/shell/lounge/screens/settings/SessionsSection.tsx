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
import { logger } from '../../../../utils/logger';
import { SectionHeading, SectionSkeleton, SettingsGroup } from './parts';
import { ShowCodeDialog, ShowCodeRow } from './ShowCode';
import { SignInMethods } from './SignInMethods';

function lastActive(session: SessionInfo): string {
  const when = `Active ${formatDistanceToNow(new Date(session.lastUsedAt), { addSuffix: true })}`;
  return session.ipAddress ? `${when} · ${session.ipAddress}` : when;
}

export function SessionsSection(): JSX.Element {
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
            secondary={lastActive(session)}
            trailing={<Pill tone="accent">This device</Pill>}
            trailingLabel="this device"
          />
        ))}
      </SettingsGroup>
      <SettingsGroup title="Other devices">
        {rest.length === 0 ? (
          <Text tone="secondary">You are not signed in anywhere else.</Text>
        ) : (
          <Stack gap="xs">
            {rest.map((session) => (
              <ListRow
                key={session.id}
                wrap
                primary={session.deviceName}
                secondary={lastActive(session)}
                trailing={
                  <IconButton
                    icon="LogOut"
                    label={`Sign out of ${session.deviceName}`}
                    variant="ghost"
                    loading={revoking === session.id}
                    disabled={revoking !== null && revoking !== session.id}
                    onClick={() => void signOut(session)}
                  />
                }
              />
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
