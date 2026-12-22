/**
 * Old addresses with no screen of their own in the new shell (#848 C5): each replaces itself in the history with the
 * screen that took its place, so Back never returns to it.
 *
 * - `/` is the inbox;
 * - `/profile` and `/profile/edit` are Settings > Profile;
 * - `/community/:communityId/edit` (with its `?tab=`) is that community's settings section, or the list.
 */
import { useEffect, type JSX } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { INBOX_PATH, communitySettingsPath } from '../../loungeRoutes';
import { noteReplacing } from '../../routeMemory';
import type { BareScreen, LoungeScreenProps } from '../screen';
import { COMMUNITY_SECTIONS } from './communitySettings/sections';
import { userSettingsPath } from './settings/sections';

function Redirect({ to }: { to: string }): null {
  const navigate = useNavigate();
  useEffect(() => {
    // The entry is replaced: the next screen's Back must not think this one came before it.
    noteReplacing();
    void navigate(to, { replace: true });
  }, [to, navigate]);
  return null;
}

/** Pure: where the classic community page's `?tab=` leads. Its "settings" tab is the Overview section. */
export function communityEditTarget(communityId: string, tab: string | null): string {
  const named = tab === 'settings' ? 'overview' : tab;
  const section = COMMUNITY_SECTIONS.find((candidate) => candidate.id === named);
  return communitySettingsPath(communityId, section?.id);
}

export function CommunityEditBody({ params }: LoungeScreenProps): JSX.Element {
  const { search } = useLocation();
  return <Redirect to={communityEditTarget(params.communityId ?? '', new URLSearchParams(search).get('tab'))} />;
}

const redirectScreen = (Body: BareScreen['Body']): BareScreen => ({ template: 'bare', blank: true, Body, useTitle: () => null });

export const ownProfileScreen = redirectScreen(() => <Redirect to={userSettingsPath('profile')} />);

export const communityEditScreen = redirectScreen(CommunityEditBody);

export default redirectScreen(() => <Redirect to={INBOX_PATH} />);
