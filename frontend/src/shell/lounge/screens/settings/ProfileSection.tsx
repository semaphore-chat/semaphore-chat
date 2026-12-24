/**
 * Settings > Profile in the new shell (#848 C4, U2), in place of the old Edit Profile page: a live preview (the
 * profile Sheet's `ProfileView` with the draft applied, as Discord shows one), then the avatar and banner fields (kit `PictureField`),
 * display name, status and "About me". Changes are a draft (`useProfileEditor`): the unsaved-changes bar
 * (`useSettingsFooter`) holds Reset and Save, as the other sections'. The preview shows exactly what
 * others will see.
 */
import { useCallback, useEffect, useRef, type JSX } from 'react';
import { Alert, Button, Card, PictureField, Stack, Text, TextField, useToasts } from '../../../../kit';
import { PROFILE_LIMITS, useProfileEditor, type PictureChange } from '../../../../data/profileEdit';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import { USER_PICTURE_MAX_BYTES } from '../../../../utils/pictureFile';
import { useSettingsChrome, useSettingsFooter } from '../../screen';
import { ProfileView } from '../../pieces/profile/ProfileView';
import { unsavedText } from './NotificationsSection';
import { SectionHeading, SectionSkeleton, SettingsGroup } from './parts';

/** The address a picture's draft shows: the picked file's preview, nothing once removed, else the saved picture. */
function useDraftPicture(change: PictureChange, savedFileId: string | null | undefined): string | undefined {
  const { blobUrl } = useAuthenticatedImage(change.kind === 'keep' ? (savedFileId ?? null) : null);
  if (change.kind === 'replace') return change.previewUrl;
  if (change.kind === 'remove') return undefined;
  return blobUrl ?? undefined;
}

export function ProfileSection(): JSX.Element {
  const editor = useProfileEditor();
  const toasts = useToasts();
  const { footerFlagged } = useSettingsChrome();
  const { saved, draft, avatar, banner, change, pick, remove } = editor;
  const avatarSrc = useDraftPicture(avatar, saved?.avatarFileId);
  const bannerSrc = useDraftPicture(banner, saved?.bannerFileId);
  // Leaving with a draft is held by the footer; a save that resolves after the section went stays quiet.
  const mounted = useRef(true);
  useEffect(
    () => () => {
      mounted.current = false;
    },
    [],
  );

  const save = useCallback(async () => {
    const done = await editor.save();
    if (done && mounted.current) toasts.show({ id: 'profile-settings', tone: 'positive', message: 'Profile saved' });
  }, [editor, toasts]);

  const invalid = Object.keys(editor.errors).length > 0;
  const footer = useSettingsFooter(
    editor.dirty ? (
      <>
        <Text tone={editor.saveError !== null || invalid || footerFlagged ? 'danger' : 'secondary'}>
          {editor.saveError ??
            (invalid ? 'Fix the fields marked above.' : footerFlagged ? 'Careful — you have unsaved changes' : unsavedText(editor.changes))}
        </Text>
        <Button variant="ghost" onClick={editor.reset} disabled={editor.saving}>
          Reset
        </Button>
        <Button variant="primary" onClick={() => void save()} loading={editor.saving}>
          Save changes
        </Button>
      </>
    ) : null,
  );

  if (editor.loading) return <SectionSkeleton title="Profile" label="Loading your profile" />;
  if (editor.error || saved === undefined)
    return (
      <Stack gap="md">
        <SectionHeading title="Profile" />
        <Alert severity="danger">Couldn&apos;t load your profile.</Alert>
      </Stack>
    );

  const preview = {
    id: saved.id,
    username: saved.username,
    name: draft.displayName.trim() || saved.username,
    status: draft.status.trim() === '' ? null : draft.status,
    bio: draft.bio.trim() === '' ? null : draft.bio,
  };

  return (
    <Stack gap="xl">
      <SectionHeading title="Profile" description="How others see you across the app." />
      <SettingsGroup title="Preview">
        <Card padding="lg">
          <ProfileView profile={preview} avatarSrc={avatarSrc} bannerSrc={bannerSrc} headingAs="h3" />
        </Card>
      </SettingsGroup>
      <PictureField
        label="Avatar"
        noun="avatar"
        shape="round"
        name={preview.name}
        maxBytes={USER_PICTURE_MAX_BYTES}
        preview={false}
        picture={avatarSrc ?? null}
        hasPicture={avatarSrc !== undefined || (avatar.kind === 'keep' && saved.avatarFileId !== null)}
        onPick={(file) => pick('avatar', file)}
        onRemove={() => remove('avatar')}
        busy={editor.saving && avatar.kind === 'replace'}
        disabled={editor.saving}
      />
      <PictureField
        label="Banner"
        noun="banner"
        shape="banner"
        name={preview.name}
        maxBytes={USER_PICTURE_MAX_BYTES}
        preview={false}
        picture={bannerSrc ?? null}
        hasPicture={bannerSrc !== undefined || (banner.kind === 'keep' && saved.bannerFileId !== null)}
        onPick={(file) => pick('banner', file)}
        onRemove={() => remove('banner')}
        busy={editor.saving && banner.kind === 'replace'}
        disabled={editor.saving}
      />
      <Stack gap="lg">
        <TextField
          label="Display name"
          value={draft.displayName}
          onChange={(value) => change('displayName', value)}
          required
          maxLength={PROFILE_LIMITS.displayName}
          autoComplete="nickname"
          helper={`Shown instead of your username, @${saved.username}.`}
          error={editor.errors.displayName}
          disabled={editor.saving}
        />
        <TextField
          label="Status"
          value={draft.status}
          onChange={(value) => change('status', value)}
          maxLength={PROFILE_LIMITS.status}
          placeholder="What are you up to?"
          helper={`${draft.status.length}/${PROFILE_LIMITS.status}`}
          error={editor.errors.status}
          disabled={editor.saving}
        />
        <TextField
          label="About me"
          value={draft.bio}
          onChange={(value) => change('bio', value)}
          multiline
          rows={4}
          maxLength={PROFILE_LIMITS.bio}
          placeholder="Tell others about yourself"
          helper={`${draft.bio.length}/${PROFILE_LIMITS.bio}`}
          error={editor.errors.bio}
          disabled={editor.saving}
        />
      </Stack>
      {footer}
    </Stack>
  );
}
