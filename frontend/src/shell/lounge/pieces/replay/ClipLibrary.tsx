/**
 * A clip library (on `useClips`): your own clips (play, download, share, show
 * on your profile, delete after a question) or another person's public ones (play and download; nothing when none). Nothing of a video
 * is fetched until Play; leaving the library takes its players with it. Its own chunk.
 */
import { useRef, useState, type JSX, type ReactNode } from 'react';
import { format } from 'date-fns';
import {
  Alert,
  AttachmentTile,
  Card,
  CardGrid,
  IconButton,
  Skeleton,
  Stack,
  Switch,
  Text,
  useConfirmDestructive,
} from '../../../../kit';
import { clipTitle, formatClipDuration, useClipActions, useClips, type Clip } from '../../../../data/clips';
import { useVideoPoster } from '../../../../hooks/useVideoPoster';
import { useVideoUrl } from '../../../../hooks/useVideoUrl';
import { formatFileSize } from '../../../../utils/format';
import { RenameClipDialog } from './RenameClipDialog';
import { ShareClipDialog } from './ShareClipDialog';

const WRAP = { overflowWrap: 'anywhere' } as const;

function ClipVideo({ clip }: { clip: Clip }): JSX.Element {
  const [play, setPlay] = useState(false);
  const url = useVideoUrl(play ? clip.fileId : null);
  const poster = useVideoPoster(clip.fileId, clip.hasThumbnail);
  return (
    <AttachmentTile
      kind="video"
      name={clipTitle(clip)}
      poster={poster}
      src={play ? (url ?? undefined) : undefined}
      fill
      onOpen={() => setPlay(true)}
    />
  );
}

export interface ClipCardProps {
  clip: Clip;
  own: boolean;
  downloading: boolean;
  onDownload(clip: Clip): void;
  onTogglePublic(clipId: string, current: boolean): void;
  onShare(clipId: string): void;
  onRename(clip: Clip): void;
  onDelete(clipId: string): void;
}

function ClipCard({ clip, own, downloading, onDownload, onTogglePublic, onShare, onRename, onDelete }: ClipCardProps): JSX.Element {
  const title = clipTitle(clip);
  return (
    <Card>
      <ClipVideo clip={clip} />
      <Stack gap="xs">
        <Text variant="name" as="h3">
          <span style={WRAP}>{title}</span>
        </Text>
        <Text variant="meta" tone="secondary" as="p">
          {`${formatClipDuration(clip.durationSeconds)} · ${formatFileSize(clip.sizeBytes)}`}
        </Text>
        <Text variant="meta" tone="secondary" as="p">
          {format(new Date(clip.capturedAt), 'MMM d, yyyy h:mm a')}
        </Text>
      </Stack>
      {own && (
        <Switch
          label="Visible on profile"
          checked={clip.isPublic}
          onChange={() => onTogglePublic(clip.id, clip.isPublic)}
        />
      )}
      <Stack direction="row" gap="xs" wrap>
        <IconButton
          icon="Download"
          label={`Download ${title}`}
          tip="Download"
          variant="ghost"
          loading={downloading}
          onClick={() => onDownload(clip)}
        />
        {own && (
          <>
            <IconButton
              icon="Pencil"
              label={`Rename ${title}`}
              tip="Rename"
              variant="ghost"
              onClick={() => onRename(clip)}
            />
            <IconButton
              icon="Share2"
              label={`Share ${title}`}
              tip="Share to channel or DM"
              variant="ghost"
              onClick={() => onShare(clip.id)}
            />
            <IconButton
              icon="Trash2"
              label={`Delete ${title}`}
              tip="Delete"
              variant="ghost"
              onClick={() => onDelete(clip.id)}
            />
          </>
        )}
      </Stack>
    </Card>
  );
}

export interface ClipLibraryProps {
  userId: string;
  own: boolean;
  /** Over another person's clips, and left out with them when they have none. */
  heading?: ReactNode;
}

function ClipGrid({ children }: { children: JSX.Element[] }): JSX.Element {
  return <CardGrid columns="wide">{children}</CardGrid>;
}

export function ClipLibrary({ userId, own, heading }: ClipLibraryProps): JSX.Element | null {
  const { clips, isLoading, error, refetch } = useClips(userId, own);
  const { togglePublic, rename, remove, download, downloadingClipId } = useClipActions();
  // `opening` counts the dialogs opened: each starts fresh, and a save that ends late closes only its own
  const [renaming, setRenaming] = useState<{ clip: Clip; open: boolean; opening: number } | null>(null);
  const [sharing, setSharing] = useState<{ id: string; open: boolean } | null>(null);
  const deleting = useRef<string | null>(null);
  const confirm = useConfirmDestructive({
    title: 'Delete Clip',
    description: 'Are you sure you want to delete this clip? This action cannot be undone.',
    confirmLabel: 'Delete',
    run: async () => {
      if (deleting.current !== null) await remove(deleting.current);
    },
    errorMessage: () => "Couldn't delete the clip. Try again.",
  });
  const askDelete = (clipId: string) => {
    deleting.current = clipId;
    confirm.request();
  };

  // Another person with no public clips shows nothing at all, not even while asking.
  if (!own && !error && !clips?.length) return null;
  if (isLoading) {
    return (
      <div role="status" aria-label="Loading clips">
        <ClipGrid>
          {[1, 2, 3].map((i) => (
            <Card key={i}>
              <Skeleton shape="rect" height="lg" />
              <Skeleton shape="text" lines={3} />
            </Card>
          ))}
        </ClipGrid>
      </div>
    );
  }
  if (error) {
    return (
      <Stack gap="sm">
        {heading}
        <Alert severity="danger" action={{ label: 'Try again', onClick: () => void refetch() }}>
          Failed to load clips
        </Alert>
      </Stack>
    );
  }
  if (!clips || clips.length === 0) {
    return (
      <Stack gap="xs">
        <Text variant="name" as="p">
          No clips yet
        </Text>
        <Text tone="secondary" as="p">
          Capture a replay while screen sharing to save your best moments.
        </Text>
      </Stack>
    );
  }
  return (
    <Stack gap="md">
      {heading}
      <Text tone="secondary" as="p">
        {own
          ? 'Manage your saved replay clips. Turn on "Visible on profile" to show a clip to others.'
          : `${clips.length} public clip${clips.length !== 1 ? 's' : ''}`}
      </Text>
      <ClipGrid>
        {clips.map((clip) => (
          <ClipCard
            key={clip.id}
            clip={clip}
            own={own}
            downloading={downloadingClipId === clip.id}
            onDownload={(c) => void download(c)}
            onTogglePublic={(id, current) => void togglePublic(id, current)}
            onShare={(id) => setSharing({ id, open: true })}
            onRename={(c) => setRenaming((last) => ({ clip: c, open: true, opening: (last?.opening ?? 0) + 1 }))}
            onDelete={askDelete}
          />
        ))}
      </ClipGrid>
      {own && sharing !== null && (
        <ShareClipDialog
          // A fresh dialog for each clip: no choice carries over.
          key={sharing.id}
          open={sharing.open}
          clipId={sharing.id}
          onClose={() => setSharing(null)}
        />
      )}
      {own && renaming !== null && (
        <RenameClipDialog
          key={renaming.opening}
          open={renaming.open}
          clip={renaming.clip}
          rename={rename}
          onClose={() =>
            setRenaming((current) =>
              current?.opening === renaming.opening ? { ...current, open: false } : current,
            )
          }
        />
      )}
      {confirm.dialog}
    </Stack>
  );
}
