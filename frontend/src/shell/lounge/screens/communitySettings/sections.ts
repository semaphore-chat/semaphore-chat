/**
 * A community's settings' sections (`/community/:communityId/settings/:section`, C4 U3a), in the nav's order (Discord's:
 * the community, then its people, then moderation). Every section is converted: the new shell shows all of them, and the
 * classic page at `/community/:id/edit` is no longer the target of any of these rows.
 */
import type { CommunitySectionId, CommunitySettingsAccess } from '../../../../data/communitySettings';

export interface CommunitySection {
  readonly id: CommunitySectionId;
  readonly name: string;
  /** The new shell shows it. Kept so a future section can be registered before it is built. */
  readonly converted: boolean;
}

export const COMMUNITY_SECTIONS: readonly CommunitySection[] = [
  { id: 'overview', name: 'Overview', converted: true },
  { id: 'channels', name: 'Channels', converted: true },
  { id: 'private-channels', name: 'Private channels', converted: true },
  { id: 'roles', name: 'Roles', converted: true },
  { id: 'custom-emoji', name: 'Custom emoji', converted: true },
  { id: 'soundboard', name: 'Soundboard', converted: true },
  { id: 'mention-groups', name: 'Mention groups', converted: true },
  { id: 'members', name: 'Members', converted: true },
  { id: 'invites', name: 'Invites', converted: true },
  { id: 'moderation', name: 'Moderation', converted: true },
];

/** Pure: the sections the user may open, in the nav's order. */
export function visibleSections(access: Pick<CommunitySettingsAccess, 'sections'>): CommunitySection[] {
  return COMMUNITY_SECTIONS.filter((section) => access.sections[section.id]);
}

/**
 * Pure: the section a path shows. The one it names when the user may open it and the new shell shows it; else the
 * first such section; null when there is none.
 */
export function convertedSectionFor(id: string | undefined, access: Pick<CommunitySettingsAccess, 'sections'>): CommunitySection | null {
  const shown = visibleSections(access).filter((section) => section.converted);
  return shown.find((section) => section.id === id) ?? shown[0] ?? null;
}
