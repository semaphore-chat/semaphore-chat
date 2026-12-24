/**
 * Community settings > Overview (C4 U3a): the community's picture, banner, name and description, as the classic
 * page's Settings tab. Changes are a draft held by the unsaved-changes bar (Reset, Save changes), as Discord's server
 * overview; new pictures upload on Save, then one PATCH carries what changed.
 */
import { useCallback, useState, type JSX } from 'react';
import { Alert, Button, PictureField, Stack, Text, TextField, useToasts } from '../../../../kit';
import {
  COMMUNITY_DESCRIPTION_MAX,
  COMMUNITY_NAME_MAX,
  CommunitySaveError,
  communityDescriptionError,
  communityNameError,
  KEEP_PICTURE,
  draftChanges,
  draftFrom,
  useCommunityDetails,
  useSaveCommunity,
  type CommunityDetails,
  type CommunityDraft,
  type PictureDraft,
} from '../../../../data/communitySettings';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import { logger } from '../../../../utils/logger';
import { COMMUNITY_PICTURE_MAX_BYTES } from '../../../../utils/pictureFile';
import { useSettingsChrome, useSettingsFooter } from '../../screen';
import { SectionHeading, SectionSkeleton, SettingsGroup } from '../settings/parts';

const unsavedText = (changes: number): string => `${changes} unsaved ${changes === 1 ? 'change' : 'changes'}`;

/** What the unsaved bar says after a failed save: which step failed. */
export function saveFailureText(error: unknown): string {
  if (error instanceof CommunitySaveError && error.step === 'avatar') return "Couldn't upload the picture. Try again.";
  if (error instanceof CommunitySaveError && error.step === 'banner') return "Couldn't upload the banner. Try again.";
  return "Couldn't save. Try again.";
}

/** What a picture's draft shows: the file waiting for Save, nothing once removed, else the saved one. */
const draftPicture = (draft: PictureDraft, saved: string | null | undefined): string | File | null =>
  draft.kind === 'replace' ? draft.file : draft.kind === 'remove' ? null : (saved ?? null);
const hasPicture = (draft: PictureDraft, savedFileId: string | null): boolean =>
  draft.kind === 'replace' || (draft.kind === 'keep' && savedFileId !== null);
/** Remove: with no saved picture, dropping the picked file is all it takes. */
const removed = (savedFileId: string | null): PictureDraft => (savedFileId === null ? KEEP_PICTURE : { kind: 'remove' });

export function OverviewSection({ communityId }: { communityId: string }): JSX.Element {
  const { details, status, refetch, query } = useCommunityDetails(communityId);
  const { save, saving } = useSaveCommunity(communityId);
  const toasts = useToasts();
  const { footerFlagged } = useSettingsChrome();
  // Null: untouched, so the form follows the saved community (another admin's change shows at once). Once edited, the
  // details it started from are kept: a later change underneath must not turn the user's one edit into a second one.
  const [edited, setEdited] = useState<{ base: CommunityDetails; draft: CommunityDraft } | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const { blobUrl: avatarSrc } = useAuthenticatedImage(details?.avatarFileId ?? null);
  const { blobUrl: bannerSrc } = useAuthenticatedImage(details?.bannerFileId ?? null);

  const draft = edited?.draft ?? (details ? draftFrom(details) : null);
  const base = edited?.base ?? details;
  const changes = draft && base ? draftChanges(draft, base) : 0;
  const nameError = draft && base && draft.name !== base.name ? communityNameError(draft.name) : null;
  const descriptionError = draft ? communityDescriptionError(draft.description) : null;

  const change = useCallback(
    (patch: Partial<CommunityDraft>) => {
      setFailure(null);
      setEdited((previous) => {
        const started = previous ?? (details ? { base: details, draft: draftFrom(details) } : null);
        return started ? { ...started, draft: { ...started.draft, ...patch } } : previous;
      });
    },
    [details],
  );
  const reset = () => {
    setFailure(null);
    setEdited(null);
  };
  const onSave = async () => {
    if (!draft || !base || nameError || descriptionError) return;
    setFailure(null);
    try {
      await save(draft, base);
      setEdited(null);
      toasts.show({ id: 'community-overview', tone: 'positive', message: 'Community saved' });
    } catch (error) {
      logger.error('Failed to save the community:', error);
      setFailure(saveFailureText(error));
    }
  };

  const footer = useSettingsFooter(
    changes > 0 ? (
      <>
        <Text tone={failure || footerFlagged ? 'danger' : 'secondary'}>
          {failure ?? (footerFlagged ? 'Careful — you have unsaved changes' : unsavedText(changes))}
        </Text>
        <Button variant="ghost" onClick={reset} disabled={saving}>
          Reset
        </Button>
        <Button variant="primary" onClick={() => void onSave()} loading={saving} disabled={nameError !== null || descriptionError !== null}>
          Save changes
        </Button>
      </>
    ) : null,
  );

  if (!details || !draft) {
    if (status === 'error' && !query.isFetching)
      return (
        <Stack gap="md">
          <SectionHeading title="Overview" />
          <Alert severity="danger" action={{ label: 'Try again', onClick: refetch }}>
            Couldn&apos;t load this community&apos;s settings.
          </Alert>
        </Stack>
      );
    return <SectionSkeleton title="Overview" label="Loading the community's settings" />;
  }

  return (
    <Stack gap="lg">
      <SectionHeading title="Overview" />
      <PictureField
        label="Community picture"
        noun="picture"
        helper="A square image of at least 128 × 128 looks best."
        shape="rounded"
        name={draft.name}
        maxBytes={COMMUNITY_PICTURE_MAX_BYTES}
        picture={draftPicture(draft.avatar, avatarSrc)}
        hasPicture={hasPicture(draft.avatar, details.avatarFileId)}
        onPick={(file) => change({ avatar: { kind: 'replace', file } })}
        onRemove={() => change({ avatar: removed(details.avatarFileId) })}
        busy={saving && draft.avatar.kind === 'replace'}
        disabled={saving}
      />
      <PictureField
        label="Banner"
        noun="banner"
        helper="A wide image, about 960 × 320, shows at the top of the community."
        shape="banner"
        name={draft.name}
        maxBytes={COMMUNITY_PICTURE_MAX_BYTES}
        picture={draftPicture(draft.banner, bannerSrc)}
        hasPicture={hasPicture(draft.banner, details.bannerFileId)}
        onPick={(file) => change({ banner: { kind: 'replace', file } })}
        onRemove={() => change({ banner: removed(details.bannerFileId) })}
        busy={saving && draft.banner.kind === 'replace'}
        disabled={saving}
      />
      <SettingsGroup title="About">
        <TextField
          label="Community name"
          value={draft.name}
          onChange={(name) => change({ name })}
          error={nameError ?? undefined}
          maxLength={COMMUNITY_NAME_MAX}
          required
          disabled={saving}
        />
        <TextField
          label="Description"
          value={draft.description}
          onChange={(description) => change({ description })}
          helper={`What your community is about. ${draft.description.length}/${COMMUNITY_DESCRIPTION_MAX}`}
          error={descriptionError ?? undefined}
          maxLength={COMMUNITY_DESCRIPTION_MAX}
          multiline
          rows={3}
          disabled={saving}
        />
      </SettingsGroup>
      {footer}
    </Stack>
  );
}
