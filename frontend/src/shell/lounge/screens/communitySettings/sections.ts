/**
 * A community's settings' sections (`/community/:communityId/settings/:section`, C4 U3a), in the nav's order (Discord's:
 * the community, then its people, then moderation). The new shell shows Overview and Invites; every other section is
 * still the old page's, and its row opens that page on the section (`/community/:id/edit?tab=`), until it is converted
 * (Channels and Private channels: U3a part 2; Members and Roles: U3b; Moderation: M2).
 */
import type { CommunitySectionId, CommunitySettingsAccess } from '../../../../data/communitySettings';

export interface CommunitySection {
  readonly id: CommunitySectionId;
  readonly name: string;
  /** The new shell shows it; false: its row opens the old page's tab. */
  readonly converted: boolean;
}

export const COMMUNITY_SECTIONS: readonly CommunitySection[] = [
  { id: 'overview', name: 'Overview', converted: true },
  { id: 'channels', name: 'Channels', converted: false },
  { id: 'private-channels', name: 'Private channels', converted: false },
  { id: 'roles', name: 'Roles', converted: false },
  { id: 'custom-emoji', name: 'Custom emoji', converted: false },
  { id: 'soundboard', name: 'Soundboard', converted: false },
  { id: 'mention-groups', name: 'Mention groups', converted: false },
  { id: 'members', name: 'Members', converted: false },
  { id: 'invites', name: 'Invites', converted: true },
  { id: 'moderation', name: 'Moderation', converted: false },
];

/** Pure: the sections the user may open, in the nav's order. */
export function visibleSections(access: Pick<CommunitySettingsAccess, 'sections'>): CommunitySection[] {
  return COMMUNITY_SECTIONS.filter((section) => access.sections[section.id]);
}

/**
 * Pure: the section a path shows. The one it names when the user may open it and the new shell shows it; else the
 * first such section; null when there is none (only old-page sections, or none at all).
 */
export function convertedSectionFor(id: string | undefined, access: Pick<CommunitySettingsAccess, 'sections'>): CommunitySection | null {
  const shown = visibleSections(access).filter((section) => section.converted);
  return shown.find((section) => section.id === id) ?? shown[0] ?? null;
}

/** The old page's tab for a section (its "Settings" tab is the Overview). */
export function classicSectionPath(communityId: string, id: CommunitySectionId): string {
  return `/community/${communityId}/edit?tab=${id === 'overview' ? 'settings' : id}`;
}
