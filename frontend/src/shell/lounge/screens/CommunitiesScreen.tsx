/**
 * The communities list (`/communities`, #848 C4): the user's communities and, for an instance admin who may see every
 * community, the ones they are not in; create a community when the instance allows it, or join one with an invite
 * link. One centred column (the kit's `SingleColumn`) on the Lounge's ground. The classic app has no `/communities`
 * page of its own: joining is by invite link, so the join action opens the invite link's `JoinInviteScreen`.
 */
import { useMemo, useState, type JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { useQuery, type UseQueryResult } from '@tanstack/react-query';
import {
  Avatar,
  Button,
  Dialog,
  ListRow,
  LoadState,
  SingleColumn,
  Skeleton,
  Stack,
  Text,
  TextField,
  useQueryLoadState,
} from '../../../kit';
import { communityControllerFindAllOptions } from '../../../api-client/@tanstack/react-query.gen';
import type { CommunityResponseDto } from '../../../api-client/types.gen';
import { toCommunitySummaries, useCanCreateCommunity, useMyCommunities } from '../../../data/myCommunities';
import { useCanPerformAction } from '../../../features/roles/useUserPermissions';
import { RBAC_ACTIONS } from '../../../constants/rbacActions';
import { useLoungeLinks } from '../links';
import type { BareScreen } from '../screen';

const TITLE = 'Communities';
const ROW_SKELETONS = 4;

/** The code in a pasted invite link (`.../#/join/CODE`) or a bare code. */
function inviteCodeFrom(value: string): string {
  const trimmed = value.trim();
  const marker = '/join/';
  const at = trimmed.lastIndexOf(marker);
  const code = at < 0 ? trimmed : trimmed.slice(at + marker.length);
  return code.split(/[?#]/, 1)[0].replace(/\/+$/, '');
}

function CommunityRows({ communities }: { communities: readonly { id: string; name: string }[] }): JSX.Element {
  const links = useLoungeLinks();
  return (
    <>
      {communities.map((community) => (
        <ListRow
          key={community.id}
          size="lg"
          primary={community.name}
          leading={<Avatar decorative name={community.name} shape="rounded" />}
          href={links.community(community.id)}
        />
      ))}
    </>
  );
}

function SkeletonRows(): JSX.Element {
  return (
    <Stack gap="xs">
      {Array.from({ length: ROW_SKELETONS }, (_, index) => (
        <Skeleton key={index} shape="rect" height="lg" />
      ))}
    </Stack>
  );
}

export function CommunitiesBody(): JSX.Element {
  const navigate = useNavigate();
  const mine = useMyCommunities();
  const canCreate = useCanCreateCommunity();
  const canDiscover = useCanPerformAction('INSTANCE', undefined, RBAC_ACTIONS.READ_ALL_COMMUNITIES);
  const discoverQuery = useQuery({ ...communityControllerFindAllOptions(), enabled: canDiscover });
  const [joinOpen, setJoinOpen] = useState(false);
  const [invite, setInvite] = useState('');
  const [inviteError, setInviteError] = useState<string | null>(null);

  const mineLoad = useQueryLoadState(mine.query, {
    notifyId: 'lounge-communities-mine',
    resetKey: 'mine',
    isEmpty: (data) => toCommunitySummaries(data).length === 0,
  });
  const discoverLoad = useQueryLoadState(discoverQuery as UseQueryResult<CommunityResponseDto[]>, {
    notifyId: 'lounge-communities-discover',
    resetKey: 'discover',
    isEmpty: (data) => toCommunitySummaries(data).length === 0,
  });
  // Discover lists what the user is not in: only once their own list is known (a failed or still-loading one cannot say).
  const mineKnown = mineLoad.status === 'ready' || mineLoad.status === 'refreshing' || mineLoad.status === 'empty';
  const mineIds = useMemo(() => new Set(mine.communities.map((community) => community.id)), [mine.communities]);
  const discoverable = useMemo(
    () => toCommunitySummaries(discoverQuery.data).filter((community) => !mineIds.has(community.id)),
    [discoverQuery.data, mineIds],
  );

  const openJoin = () => {
    setInvite('');
    setInviteError(null);
    setJoinOpen(true);
  };
  const join = () => {
    const code = inviteCodeFrom(invite);
    if (code === '') {
      setInviteError('Enter an invite link or code.');
      return;
    }
    setJoinOpen(false);
    void navigate(`/join/${encodeURIComponent(code)}`);
  };

  return (
    <SingleColumn
      title={TITLE}
      lead="The communities you belong to on this server."
      width="wide"
      footer={
        <Text variant="small" tone="secondary">
          Join a community with an invite link from one of its members.
        </Text>
      }
    >
      <Stack gap="lg">
        <Stack direction="row" gap="sm" wrap>
          {canCreate && (
            <Button variant="primary" onClick={() => void navigate('/community/create')}>
              Create a community
            </Button>
          )}
          <Button variant={canCreate ? 'soft' : 'primary'} onClick={openJoin}>
            Join with an invite
          </Button>
        </Stack>

        <Stack gap="sm">
          <Text variant="section" as="h2">
            Your communities
          </Text>
          <LoadState
            state={mineLoad}
            label="Communities"
            errorTitle="Couldn't load your communities"
            skeleton={<SkeletonRows />}
            empty={
              <Text tone="secondary">
                {canCreate
                  ? "You're not in any community yet. Create one, or join one with an invite link."
                  : "You're not in any community yet. Join one with an invite link."}
              </Text>
            }
          >
            <CommunityRows communities={mine.communities} />
          </LoadState>
        </Stack>

        {canDiscover && mineKnown && (
          <Stack gap="sm">
            <Text variant="section" as="h2">
              Discover
            </Text>
            <LoadState
              state={discoverLoad}
              label="Discoverable communities"
              errorTitle="Couldn't load communities"
              skeleton={<SkeletonRows />}
              empty={<Text tone="secondary">No other communities on this server.</Text>}
            >
              {discoverable.length === 0 ? (
                <Text tone="secondary">You&apos;re in every community on this server.</Text>
              ) : (
                <CommunityRows communities={discoverable} />
              )}
            </LoadState>
          </Stack>
        )}
      </Stack>

      <Dialog
        open={joinOpen}
        onClose={() => setJoinOpen(false)}
        title="Join a community"
        description="Paste an invite link or enter its code."
        actions={
          <>
            <Button variant="ghost" onClick={() => setJoinOpen(false)}>
              Cancel
            </Button>
            <Button variant="primary" onClick={join}>
              Join
            </Button>
          </>
        }
      >
        <TextField
          label="Invite link or code"
          value={invite}
          onChange={(value) => {
            setInvite(value);
            setInviteError(null);
          }}
          error={inviteError ?? undefined}
          placeholder="https://…/#/join/…"
          autoComplete="off"
        />
      </Dialog>
    </SingleColumn>
  );
}

const communitiesScreen: BareScreen = {
  template: 'bare',
  Body: CommunitiesBody,
  useTitle: () => TITLE,
};

export default communitiesScreen;
