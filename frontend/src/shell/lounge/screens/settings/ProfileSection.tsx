/**
 * Settings > Profile in the new shell (#848 C4, U2), in place of the old Edit Profile page: a live preview (the
 * profile Sheet's `ProfileView` with the draft applied, as Discord shows one), then the avatar and banner pickers,
 * display name, status and "About me". Changes are a draft (`useProfileEditor`): the unsaved-changes bar
 * (`useSettingsFooter`) holds Reset and Save, as the other sections'. No cropping yet: a picture is drawn to cover
 * its shape, and the preview shows exactly what others will see.
 */
import { useCallback, useEffect, useRef, useState, type ChangeEvent, type JSX } from 'react';
import { Alert, Button, Card, Icon, Stack, Text, TextField, useToasts } from '../../../../kit';
import { PICTURE_TYPES, PROFILE_LIMITS, useProfileEditor, type Picture, type PictureChange } from '../../../../data/profileEdit';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import { useSettingsChrome, useSettingsFooter } from '../../screen';
import { ProfileView } from '../../pieces/profile/ProfileView';
import { unsavedText } from './NotificationsSection';
import { SectionHeading, SectionSkeleton, SettingsGroup } from './parts';

const PICTURE_NAMES: Record<Picture, string> = { avatar: 'avatar', banner: 'banner' };

/** The address a picture's draft shows: the picked file's preview, nothing once removed, else the saved picture. */
function useDraftPicture(change: PictureChange, savedFileId: string | null | undefined): string | undefined {
  const { blobUrl } = useAuthenticatedImage(change.kind === 'keep' ? (savedFileId ?? null) : null);
  if (change.kind === 'replace') return change.previewUrl;
  if (change.kind === 'remove') return undefined;
  return blobUrl ?? undefined;
}

interface PicturePickerProps {
  picture: Picture;
  /** A picture shows now (saved or picked): offer Remove. */
  shown: boolean;
  disabled: boolean;
  onPick(file: File): string | null;
  onRemove(): void;
}

/** Change and Remove for one picture, with a hidden file input behind Change. A refused file says why. */
function PicturePicker({ picture, shown, disabled, onPick, onRemove }: PicturePickerProps): JSX.Element {
  const input = useRef<HTMLInputElement>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const name = PICTURE_NAMES[picture];
  const picked = (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    // The same file can be picked again after a Remove.
    event.target.value = '';
    if (file !== undefined) setProblem(onPick(file));
  };
  return (
    <Stack gap="sm">
      <Stack direction="row" gap="sm" wrap>
        <Button variant="soft" startIcon={<Icon name="Image" size="sm" />} disabled={disabled} onClick={() => input.current?.click()}>
          {`Change ${name}`}
        </Button>
        {shown && (
          <Button
            variant="ghost"
            startIcon={<Icon name="Trash2" size="sm" />}
            disabled={disabled}
            onClick={() => {
              setProblem(null);
              onRemove();
            }}
          >
            {`Remove ${name}`}
          </Button>
        )}
      </Stack>
      <input
        ref={input}
        type="file"
        accept={PICTURE_TYPES.join(',')}
        hidden
        aria-label={`Choose a new ${name}`}
        data-testid={`profile-${picture}-input`}
        onChange={picked}
      />
      {problem !== null && <Alert severity="danger">{problem}</Alert>}
    </Stack>
  );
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
      <SettingsGroup title="Avatar">
        <PicturePicker
          picture="avatar"
          shown={avatarSrc !== undefined || (avatar.kind === 'keep' && saved.avatarFileId !== null)}
          disabled={editor.saving}
          onPick={(file) => pick('avatar', file)}
          onRemove={() => remove('avatar')}
        />
      </SettingsGroup>
      <SettingsGroup title="Banner">
        <PicturePicker
          picture="banner"
          shown={bannerSrc !== undefined || (banner.kind === 'keep' && saved.bannerFileId !== null)}
          disabled={editor.saving}
          onPick={(file) => pick('banner', file)}
          onRemove={() => remove('banner')}
        />
      </SettingsGroup>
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
