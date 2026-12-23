/**
 * A person's profile as the new shell shows it (#848 C4, U2): the kit `ProfileCover` (banner and avatar), their name
 * and handle, their status and their "About me", in a community their "Member since" and roles, then the caller's
 * actions. The profile Sheet, the 1:1 conversation's
 * right island and Settings > Profile's preview all draw this one view.
 */
import type { JSX, ReactNode } from 'react';
import { Pill, ProfileCover, Skeleton, Stack, Text, personColour, useRoleColour, type Presence } from '../../../../kit';
import type { PublicProfile } from '../../../../data/profile';
import type { ProfileMembership } from '../../../../data/members';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';

/** Long names, handles and words wrap instead of widening the view; the bio keeps its line breaks. */
const WRAP = { overflowWrap: 'anywhere' } as const;
const PARAGRAPHS = { whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' } as const;
/** A role's list item adds no box: the Pill is what the row lays out. */
const ITEM = { display: 'contents' } as const;

export type ProfileViewData = Pick<PublicProfile, 'id' | 'name' | 'username' | 'status' | 'bio'>;

export interface ProfileViewProps {
  profile: ProfileViewData;
  avatarSrc?: string;
  bannerSrc?: string;
  presence?: Presence;
  /** The name's heading level: `h2` in a Sheet or an island, `h3` inside a settings section. */
  headingAs?: 'h2' | 'h3';
  /**
   * What the community it was opened in knows of them (Discord's profile): "Member since" and every role but the
   * default one, highest first. None outside a community.
   */
  membership?: ProfileMembership;
  /** Buttons under the profile: Message, the friend button, Edit profile. */
  actions?: ReactNode;
}

/** A role's pill, with a dot in its colour when it has one. */
function RolePill({ name, colour }: { name: string; colour?: string | null }): JSX.Element {
  return <Pill dotColour={useRoleColour(colour)}>{name}</Pill>;
}

export function ProfileView({ profile, avatarSrc, bannerSrc, presence, headingAs = 'h2', membership, actions }: ProfileViewProps): JSX.Element {
  const sectionAs = headingAs === 'h2' ? 'h3' : 'h4';
  return (
    <Stack gap="lg">
      <ProfileCover name={profile.name} colour={personColour(profile.id)} avatarSrc={avatarSrc} bannerSrc={bannerSrc} presence={presence} />
      <Stack gap="xs">
        <Text variant="title" as={headingAs}>
          <span style={WRAP}>{profile.name}</span>
        </Text>
        <Text variant="meta" tone="secondary" as="p">
          <span style={WRAP}>@{profile.username}</span>
        </Text>
      </Stack>
      {profile.status !== null && (
        <Text as="p">
          <span style={WRAP}>{profile.status}</span>
        </Text>
      )}
      {profile.bio !== null && (
        <Stack gap="xs">
          <Text variant="section" as={sectionAs}>
            About me
          </Text>
          <Text as="p">
            <span style={PARAGRAPHS}>{profile.bio}</span>
          </Text>
        </Stack>
      )}
      {membership !== undefined && membership.memberSince !== '' && (
        <Stack gap="xs">
          <Text variant="section" as={sectionAs}>
            Member since
          </Text>
          <Text as="p">{membership.memberSince}</Text>
        </Stack>
      )}
      {membership !== undefined && membership.roles.length > 0 && (
        <Stack gap="xs">
          <Text variant="section" as={sectionAs}>
            Roles
          </Text>
          <div role="list" aria-label="Roles">
            <Stack gap="xs" direction="row" wrap>
              {membership.roles.map((role, index) => (
                <span key={`${index}-${role}`} role="listitem" style={ITEM}>
                  <RolePill name={role} colour={membership.colours?.[index]} />
                </span>
              ))}
            </Stack>
          </div>
        </Stack>
      )}
      {actions}
    </Stack>
  );
}

/** The view with its pictures read from the profile's file ids. */
export function ProfileViewConnected({
  profile,
  ...rest
}: Omit<ProfileViewProps, 'avatarSrc' | 'bannerSrc' | 'profile'> & { profile: PublicProfile }): JSX.Element {
  const { blobUrl: avatar } = useAuthenticatedImage(profile.avatarFileId);
  const { blobUrl: banner } = useAuthenticatedImage(profile.bannerFileId);
  return <ProfileView profile={profile} avatarSrc={avatar ?? undefined} bannerSrc={banner ?? undefined} {...rest} />;
}

/** A profile while it loads. Announced by its label. */
export function ProfileSkeleton(): JSX.Element {
  return (
    <div role="status" aria-label="Loading profile">
      <Stack gap="lg">
        <Skeleton shape="rect" height="lg" />
        <Skeleton shape="circle" size="xl" />
        <Skeleton shape="text" lines={2} />
        <Skeleton shape="text" lines={3} />
      </Stack>
    </div>
  );
}
