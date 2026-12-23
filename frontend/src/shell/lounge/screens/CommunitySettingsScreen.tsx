/**
 * A community's settings (`/community/:communityId/settings` and `.../settings/:section`) on the `settings` template
 * (#848 C4): Overview, Channels, Private channels, Roles, Custom emoji, Soundboard, Mention groups, Members, Invites and
 * Moderation in the new shell, and "Delete community" at the foot of the nav, as Discord's server settings.
 *
 * Each section shows only to someone who may manage it (`useCommunitySettingsAccess`: the classic page's and the
 * server's gates); the community menu offers "Community settings" when any section shows. The list path shows the list
 * on a phone and the first section beside it at compact and wide. Back (and Escape at compact and wide) leaves to where
 * settings were opened from in this community, else to the community.
 */
import { startTransition, useEffect, useState, type JSX } from 'react';
import { navigateAfterLayers } from '../../../data/systemBack';
import { useNavigate } from 'react-router-dom';
import { Alert, Button, Icon, ListRow, Stack, Text, useScreenEscape, useToasts, useWidthRange, ESCAPE_PRIORITY } from '../../../kit';
import { useCommunity } from '../../../data/communities';
import { useCommunitySettingsAccess } from '../../../data/communitySettings';
import { useActiveChannelCall } from '../../../data/callBar';
import { communitySettingsPath } from '../../loungeRoutes';
import { shownPathname } from '../../routeMemory';
import { forgetSettingsReturn, noteSettingsEntry, settingsReturnPath } from '../../settingsReturn';
import { useSettingsChrome, type LoungeParams, type LoungeScreenProps, type SettingsScreen } from '../screen';
import { SectionHeading, SectionSkeleton } from './settings/parts';
import { OverviewSection } from './communitySettings/OverviewSection';
import { InvitesSection } from './communitySettings/InvitesSection';
import { ChannelsSection } from './communitySettings/ChannelsSection';
import { PrivateChannelsSection } from './communitySettings/PrivateChannelsSection';
import { RolesSection } from './communitySettings/RolesSection';
import { MembersSection } from './communitySettings/MembersSection';
import { CustomEmojiSection } from './communitySettings/CustomEmojiSection';
import { SoundboardSection } from './communitySettings/SoundboardSection';
import { MentionGroupsSection } from './communitySettings/MentionGroupsSection';
import { ModerationSection } from './communitySettings/ModerationSection';
import { useDeleteCommunityConfirm } from './communitySettings/DeleteCommunityDialog';
import { convertedSectionFor, visibleSections } from './communitySettings/sections';

/** Where Back leaves to: where settings were opened from, if that is in this community; else the community. */
export function communitySettingsReturn(communityId: string, opened: string): string {
  const home = `/community/${communityId}`;
  return opened === home || opened.startsWith(`${home}/`) ? opened : home;
}

/** Leaves settings, unless unsaved changes hold the section: then the footer is flagged instead (Discord). */
function useLeave(communityId: string): () => void {
  const navigate = useNavigate();
  const { hasFooter, flagFooter } = useSettingsChrome();
  return () => {
    if (hasFooter) {
      flagFooter();
      return;
    }
    const to = communitySettingsReturn(communityId, settingsReturnPath());
    forgetSettingsReturn();
    startTransition(() => void navigate(to));
  };
}

function CommunitySettingsNav({ params }: LoungeScreenProps): JSX.Element {
  const communityId = params.communityId ?? '';
  const navigate = useNavigate();
  const toasts = useToasts();
  const { hasFooter, flagFooter } = useSettingsChrome();
  const leave = useLeave(communityId);
  const { community } = useCommunity(communityId);
  const access = useCommunitySettingsAccess(communityId);
  const activeCall = useActiveChannelCall();
  const phone = useWidthRange() === 'phone';
  const name = community?.name ?? null;
  // Kept while the delete works, should the community's record go first.
  const [lastName, setLastName] = useState(name);
  if (name !== null && name !== lastName) setLastName(name);
  const deletedName = name ?? lastName ?? '';
  const remove = useDeleteCommunityConfirm({
    communityId,
    name: deletedName,
    onDeleted: () => {
      // The community's records go, but its LiveKit room does not: hang up first if this tab is in it.
      if (activeCall?.communityId === communityId) activeCall.leave();
      forgetSettingsReturn();
      toasts.show({ id: 'community-deleted', tone: 'positive', message: `Deleted ${deletedName}` });
      // A late answer can find the user somewhere else already: they stay there.
      const home = `/community/${communityId}`;
      const shown = shownPathname();
      if (shown !== null && shown !== home && !shown.startsWith(`${home}/`)) return;
      // As Leave community: once the closed dialog's history entry is gone.
      navigateAfterLayers(() => startTransition(() => void navigate('/', { replace: true })));
    },
  });
  // After the frame noted this path (its layout effect), so the path before it is where settings were opened from.
  useEffect(() => noteSettingsEntry(), []);
  useScreenEscape(() => {
    if (phone) return false;
    leave();
    return true;
  }, ESCAPE_PRIORITY.conversation);
  /** Goes to a path, unless unsaved changes hold the section. */
  const go = (to: string) => {
    if (hasFooter) flagFooter();
    else startTransition(() => void navigate(to));
  };
  const current = convertedSectionFor(params.section, access);
  // The list path names no section: a phone shows only the list, so nothing is chosen.
  const chosen = params.section !== undefined || !phone;

  return (
    <Stack gap="xs">
      <ListRow primary={name ? `Back to ${name}` : 'Back'} leading={<Icon name="ArrowLeft" size="md" />} onClick={leave} />
      {access.ready &&
        visibleSections(access).map((section) => (
          <ListRow
            key={section.id}
            primary={section.name}
            selected={chosen && current?.id === section.id}
            chevron={phone}
            onClick={() => go(communitySettingsPath(communityId, section.id))}
          />
        ))}
      {access.ready && access.deleteCommunity && name !== null && (
        <Button variant="quietDanger" startIcon={<Icon name="Trash2" size="sm" />} onClick={remove.request}>
          Delete community
        </Button>
      )}
      {remove.dialog}
    </Stack>
  );
}

function CommunitySettingsContent({ params }: LoungeScreenProps): JSX.Element {
  const communityId = params.communityId ?? '';
  const access = useCommunitySettingsAccess(communityId);
  const leave = useLeave(communityId);
  if (!access.ready) return <SectionSkeleton title="Community settings" label="Loading the community's settings" />;
  const section = convertedSectionFor(params.section, access);
  if (section === null) {
    const others = visibleSections(access).length > 0 || access.deleteCommunity;
    return (
      <Stack gap="md">
        <SectionHeading title="Community settings" />
        {others ? (
          <Text tone="secondary">Pick a section from the list.</Text>
        ) : (
          <Alert severity="info" action={{ label: 'Back', onClick: leave }}>
            You don&apos;t have access to this community&apos;s settings.
          </Alert>
        )}
      </Stack>
    );
  }
  switch (section.id) {
    case 'channels':
      return <ChannelsSection communityId={communityId} rights={access.channels} />;
    case 'private-channels':
      return <PrivateChannelsSection communityId={communityId} rights={access.channels} />;
    case 'roles':
      return <RolesSection communityId={communityId} rights={access.roles} />;
    case 'members':
      return <MembersSection communityId={communityId} rights={access.members} />;
    case 'custom-emoji':
      return <CustomEmojiSection communityId={communityId} />;
    case 'soundboard':
      return <SoundboardSection communityId={communityId} rights={access.soundboard} />;
    case 'mention-groups':
      return <MentionGroupsSection communityId={communityId} rights={access.mentionGroups} />;
    case 'invites':
      return <InvitesSection communityId={communityId} deleteInvite={access.deleteInvite} deleteAnyInvite={access.deleteAnyInvite} />;
    case 'moderation':
      return <ModerationSection communityId={communityId} rights={access.moderation} />;
    default:
      return <OverviewSection communityId={communityId} />;
  }
}

/**
 * The community's name (the nav island's title at compact and wide); on a phone, a section's path is named after the
 * section (the header beside Back).
 */
function useCommunitySettingsTitle(params: LoungeParams): string | null {
  const communityId = params.communityId ?? '';
  const { community } = useCommunity(communityId);
  const access = useCommunitySettingsAccess(communityId);
  const phone = useWidthRange() === 'phone';
  if (phone && params.section !== undefined) {
    return access.ready ? (convertedSectionFor(params.section, access)?.name ?? 'Community settings') : null;
  }
  return community?.name ?? 'Community settings';
}

/** The list path's screen: a phone shows the list. */
export const communitySettingsListScreen: SettingsScreen = {
  template: 'settings',
  place: 'community',
  phonePane: 'nav',
  Nav: CommunitySettingsNav,
  navLabel: 'Settings sections',
  Content: CommunitySettingsContent,
  phoneBackTo: (params) => communitySettingsPath(params.communityId ?? ''),
  useTitle: useCommunitySettingsTitle,
};

/** A section's screen: a phone shows the section, with Back to the list. */
export const communitySettingsSectionScreen: SettingsScreen = { ...communitySettingsListScreen, phonePane: 'content' };

/** Used by the list path's route: the section path's route loads the same module (`communitySettingsSectionScreen`). */
export default communitySettingsListScreen;
