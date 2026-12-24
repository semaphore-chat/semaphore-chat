import { useEffect, useId, useRef, useState, type ChangeEvent, type JSX } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { PICTURE_TYPES, checkPicture } from '../../utils/pictureFile';
import { Button } from '../controls/Button';
import { Alert } from '../display/Alert';
import { Avatar } from '../display/Avatar';
import { Icon } from '../display/Icon';
import { Stack } from '../layout/Stack';
import { kitTheme } from '../theme/KitProvider';
import { Text } from '../typography/Text';

/** How the picture is shown: a person's (`round`), a community's (`rounded`), or a 3:1 banner. */
export type PictureShape = 'round' | 'rounded' | 'banner';

export interface PictureFieldProps {
  /** Names the field: "Avatar", "Community picture", "Banner". */
  label: string;
  /** What the buttons call it: "Upload avatar", "Remove banner". */
  noun: string;
  /** A line under the label: the sizes that look right. */
  helper?: string;
  shape: PictureShape;
  /** What shows now: the address of a picture, a picked file waiting to be saved, or nothing. */
  picture: string | File | null;
  /** There is a picture, even while its address loads: the buttons say Change and Remove. */
  hasPicture: boolean;
  /** For the avatar's letters while there is no picture. */
  name: string;
  /** A file that passed the type and size checks. */
  onPick(file: File): void;
  onRemove(): void;
  /** This picture is uploading. */
  busy?: boolean;
  disabled?: boolean;
}

const BannerBox = styled('div')(({ theme }) => ({
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
  width: '100%',
  maxWidth: `${tokens.layout.dialogMd}px`,
  aspectRatio: '3 / 1',
  borderRadius: `${tokens.radius.card}px`,
  overflow: 'hidden',
  background: kitTheme(theme).palette.fill,
}));

const BannerPicture = styled('img')({ display: 'block', width: '100%', height: '100%', objectFit: 'cover' });

/** The address of a file: made when the file changes, revoked when it goes (StrictMode included). */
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

/**
 * A profile's or community's picture or banner: how it looks now, Upload (a file input behind a Button) and Remove.
 * A file of the wrong type or too large says why. It changes nothing itself: the owner keeps the draft and uploads.
 */
export function PictureField({
  label,
  noun,
  helper,
  shape,
  picture,
  hasPicture,
  name,
  onPick,
  onRemove,
  busy = false,
  disabled = false,
}: PictureFieldProps): JSX.Element {
  const input = useRef<HTMLInputElement>(null);
  const labelId = useId();
  const helperId = useId();
  const [problem, setProblem] = useState<string | null>(null);
  const file = picture instanceof File ? picture : null;
  const fileUrl = useFileUrl(file);
  const src = file ? (fileUrl ?? undefined) : typeof picture === 'string' ? picture : undefined;
  const blocked = busy || disabled;

  const picked = (event: ChangeEvent<HTMLInputElement>) => {
    const next = event.target.files?.[0];
    // The same file again must fire `change` next time.
    event.target.value = '';
    if (!next) return;
    const refused = checkPicture(next);
    setProblem(refused);
    if (refused === null) onPick(next);
  };

  return (
    <div role="group" aria-labelledby={labelId}>
      <Stack gap="sm" align="start">
        <Stack gap="xs">
          <div id={labelId}>
            <Text variant="name" as="h3">
              {label}
            </Text>
          </div>
          {helper !== undefined && (
            <div id={helperId}>
              <Text tone="secondary">{helper}</Text>
            </div>
          )}
        </Stack>
        {shape === 'banner' ? (
          <BannerBox>
            {src !== undefined ? <BannerPicture src={src} alt="" /> : <Text tone="secondary">{`No ${noun}`}</Text>}
          </BannerBox>
        ) : (
          <Avatar name={name || '?'} src={src} size="xl" shape={shape === 'round' ? 'circle' : 'rounded'} decorative />
        )}
        <Stack gap="sm" direction="row" wrap>
          <Button
            variant="soft"
            startIcon={<Icon name="Image" size="sm" />}
            onClick={() => input.current?.click()}
            loading={busy}
            disabled={disabled}
            aria-describedby={helper !== undefined ? helperId : undefined}
          >
            {`${hasPicture ? 'Change' : 'Upload'} ${noun}`}
          </Button>
          {hasPicture && (
            <Button
              variant="quietDanger"
              disabled={blocked}
              onClick={() => {
                setProblem(null);
                onRemove();
              }}
            >
              {`Remove ${noun}`}
            </Button>
          )}
        </Stack>
        <input
          ref={input}
          type="file"
          accept={PICTURE_TYPES.join(',')}
          hidden
          disabled={blocked}
          aria-label={`Choose a new ${noun}`}
          onChange={picked}
        />
        {problem !== null && <Alert severity="danger">{problem}</Alert>}
      </Stack>
    </div>
  );
}
