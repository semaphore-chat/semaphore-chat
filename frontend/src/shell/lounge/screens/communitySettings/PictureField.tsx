/**
 * A community's picture or banner in its Overview: what shows now (the saved one, a new file waiting for Save, or
 * none), "Upload" (a file input behind a Button) and "Remove", as Discord's server overview. A draft only: the file is
 * uploaded when the section is saved (`useSaveCommunity`).
 *
 * Local to community settings for now; one shared kit field (with the profile's) is a follow-up.
 */
import { useEffect, useId, useRef, useState, type ChangeEvent, type JSX } from 'react';
import { Avatar, Button, Icon, Stack, Text } from '../../../../kit';
import { KEEP_PICTURE, type PictureDraft } from '../../../../data/communitySettings';

/** Image types the upload takes (the classic form's `image/*`). */
const ACCEPT = 'image/*';

export interface PictureFieldProps {
  kind: 'avatar' | 'banner';
  /** "Community picture", "Banner". */
  label: string;
  /** A line under the label: the sizes that look right. */
  helper: string;
  /** The saved picture's address (an authenticated file's blob URL), or null. */
  savedSrc: string | null;
  /** The saved picture exists, even while its address loads. */
  hasSaved: boolean;
  value: PictureDraft;
  onChange(value: PictureDraft): void;
  /** For the avatar's letters while there is no picture. */
  name: string;
  disabled?: boolean;
}

/** The address of a file waiting for Save: made when the file changes, revoked when it goes (StrictMode included). */
function useFileUrl(file: File | null): string | null {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    if (!file) {
      setUrl(null);
      return;
    }
    const next = URL.createObjectURL(file);
    setUrl(next);
    return () => URL.revokeObjectURL(next);
  }, [file]);
  return url;
}

export function PictureField({ kind, label, helper, savedSrc, hasSaved, value, onChange, name, disabled }: PictureFieldProps): JSX.Element {
  const input = useRef<HTMLInputElement>(null);
  const labelId = useId();
  const fileUrl = useFileUrl(value.kind === 'replace' ? value.file : null);
  const src = value.kind === 'replace' ? fileUrl : value.kind === 'remove' ? null : savedSrc;
  const showsPicture = value.kind === 'replace' || (value.kind === 'keep' && hasSaved);

  const pick = (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    // The same file again must fire `change` next time.
    event.target.value = '';
    if (file) onChange({ kind: 'replace', file });
  };
  // Remove: a new file goes back to the saved picture's absence only if there was none; else the saved one is removed.
  const remove = () => onChange(value.kind === 'replace' && !hasSaved ? KEEP_PICTURE : { kind: 'remove' });

  const preview =
    kind === 'avatar' ? (
      <Avatar name={name || '?'} src={src ?? undefined} size="xl" shape="rounded" decorative />
    ) : src ? (
      <img
        src={src}
        alt=""
        style={{ display: 'block', width: 480, maxWidth: '100%', aspectRatio: '3 / 1', objectFit: 'cover', borderRadius: 10 }}
      />
    ) : (
      <Text tone="dim">No banner</Text>
    );

  return (
    <Stack gap="sm" align="start">
      <Stack gap="xs">
        <div id={labelId}>
          <Text variant="name" as="h3">
            {label}
          </Text>
        </div>
        <Text tone="secondary">{helper}</Text>
      </Stack>
      {preview}
      <Stack gap="sm" direction="row" wrap>
        <Button
          variant="soft"
          startIcon={<Icon name="Image" size="sm" />}
          onClick={() => input.current?.click()}
          disabled={disabled}
        >
          {showsPicture ? `Change ${kind === 'avatar' ? 'picture' : 'banner'}` : `Upload ${kind === 'avatar' ? 'picture' : 'banner'}`}
        </Button>
        {showsPicture && (
          <Button variant="quietDanger" onClick={remove} disabled={disabled}>
            {`Remove ${kind === 'avatar' ? 'picture' : 'banner'}`}
          </Button>
        )}
      </Stack>
      <input
        ref={input}
        type="file"
        accept={ACCEPT}
        hidden
        aria-labelledby={labelId}
        onChange={pick}
        data-testid={`${kind}-file`}
      />
    </Stack>
  );
}
