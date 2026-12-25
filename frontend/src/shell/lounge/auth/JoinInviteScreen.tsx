/**
 * Joining by invite in the Lounge: one card (kit SingleColumn), the invite
 * looked up before joining. A signed-in member
 * accepts it and lands in the first community joined (or home); a signed-out
 * visitor registers with the code from the link, which the server redeems as
 * part of registration, so the code is never shown as a field.
 */
import { useEffect, type JSX } from 'react';
import { useNavigate, useParams } from 'react-router-dom';
import {
  Alert,
  Button,
  SingleColumn,
  Skeleton,
  Stack,
  Text,
} from '../../../kit';
import {
  useAcceptInvite,
  useHasSession,
  useInvite,
  usePublicSettings,
  type LoginLocationState,
  type RegisterOutcome,
} from '../../../data/auth';
import { RegisterForm } from './RegisterForm';
import { ProviderButton } from './ProviderButton';

/** The invite's expiry. */
function formatDate(date: Date | string): string {
  return new Date(date).toLocaleDateString('en-US', {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  });
}

export function JoinInviteScreen(): JSX.Element {
  const { inviteCode } = useParams<{ inviteCode: string }>();
  const navigate = useNavigate();
  const settings = usePublicSettings();
  const { invite, pending, unusable, reason } = useInvite(inviteCode);
  const signedIn = useHasSession();
  const accept = useAcceptInvite();

  // The route always has the code; a direct render without one has nothing to join.
  useEffect(() => {
    if (!inviteCode) navigate('/', { replace: true });
  }, [inviteCode, navigate]);

  const name = settings?.name || 'Semaphore Chat';

  if (pending) {
    return (
      <SingleColumn title="Join the community">
        <div role="status" aria-label="Loading invite">
          <Stack gap="md">
            <Skeleton shape="text" lines={2} />
            <Skeleton shape="rect" height="lg" />
          </Stack>
        </div>
      </SingleColumn>
    );
  }

  if (unusable || !invite) {
    return (
      <SingleColumn
        title="Invite invalid"
        lead={reason ?? 'This invite is invalid or has expired'}
        footer={
          <Stack gap="xs">
            <Button variant="text" onClick={() => navigate('/')}>
              Go to Semaphore
            </Button>
          </Stack>
        }
      >
        <Text variant="body" tone="secondary" as="p">
          Ask whoever invited you for a new link.
        </Text>
      </SingleColumn>
    );
  }

  const creator = invite.createdBy?.username;
  const lead = creator
    ? (
        // One text node, so a long unbroken username wraps inside the card.
        <span style={{ overflowWrap: 'anywhere' }}>{`You've been invited by @${creator}`}</span>
      )
    : `You've been invited to join ${name}.`;
  const meta = (invite.maxUses !== null || invite.validUntil !== null) && (
    <Stack gap="xs">
      {invite.maxUses !== null && (
        <Text variant="meta" tone="secondary">
          {`${invite.uses} of ${invite.maxUses} uses`}
        </Text>
      )}
      {invite.validUntil !== null && (
        <Text variant="meta" tone="secondary">{`Expires ${formatDate(invite.validUntil)}`}</Text>
      )}
    </Stack>
  );

  if (signedIn) {
    const handleAccept = async () => {
      if (!inviteCode) return;
      const result = await accept.accept(inviteCode);
      if (!result) return;
      const firstJoined = result.joined[0];
      navigate(firstJoined ? `/community/${firstJoined.id}` : '/', { replace: true });
    };

    return (
      <SingleColumn title={name} lead={lead}>
        <Stack gap="md">
          {meta}
          {accept.error && <Alert severity="danger">{accept.error}</Alert>}
          <Button variant="primary" fullWidth loading={accept.pending} onClick={handleAccept}>
            Accept invite
          </Button>
        </Stack>
      </SingleColumn>
    );
  }

  // Registration redeems the code and joins its communities, then signs in:
  // there is nothing more to join here.
  const handleRegistered = (outcome: RegisterOutcome) => {
    if (outcome === 'signedIn') {
      navigate('/', { replace: true });
    } else if (outcome === 'signInFailed') {
      navigate('/login', {
        replace: true,
        state: { notice: 'Account created. Sign in to continue.' } satisfies LoginLocationState,
      });
    }
  };

  const provider = settings?.oidc ?? null;
  const passwordSignIn = settings?.passwordSignIn !== false;
  const joinPath = `/join/${encodeURIComponent(inviteCode ?? '')}`;

  return (
    <SingleColumn
      title={name}
      lead={lead}
      footer={
        passwordSignIn ? (
        <Stack gap="xs">
          <Button
            variant="text"
            onClick={() =>
              navigate('/login', {
                state: { returnTo: joinPath } satisfies LoginLocationState,
              })
            }
          >
            Already have an account? Sign in
          </Button>
        </Stack>
        ) : undefined
      }
    >
      <Stack gap="md">
        {meta}
        {provider && (
          <ProviderButton provider={provider} returnTo={joinPath} primary={!passwordSignIn} />
        )}
        {passwordSignIn && (
          <RegisterForm code={inviteCode} submitLabel="Join the community" onRegistered={handleRegistered} />
        )}
      </Stack>
    </SingleColumn>
  );
}
