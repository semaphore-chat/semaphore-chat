import { useEffect, useId, useRef, useState, type ChangeEvent, type JSX } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { PICTURE_INPUT_MAX_BYTES, PICTURE_TYPES, checkPicture, inMegabytes } from '../../utils/pictureFile';
import { Button } from '../controls/Button';
import { Alert } from '../display/Alert';
import { Avatar } from '../display/Avatar';
import { Icon } from '../display/Icon';
import { Stack } from '../layout/Stack';
import { kitTheme } from '../theme/KitProvider';
import { Text } from '../typography/Text';
import type { PictureShape } from './cropMath';
import { openPicture, type PictureSource } from './openPicture';
import { PictureCrop } from './PictureCrop';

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
  /** The most the server takes for this picture: checked on the file handed over. */
  maxBytes: number;
  /** False leaves the field's own preview out, where the screen already shows the picture. */
  preview?: boolean;
  /** The file to keep: the cropped picture, or a moving one as picked. */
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
 * A picked picture is cropped first (`PictureCrop`); a moving one is taken as it is. A file of the wrong type, too
 * large or that can't be opened says why. It changes nothing itself: the owner keeps the draft and uploads.
 */
export function PictureField({
  label,
  noun,
  helper,
  shape,
  picture,
  hasPicture,
  name,
  maxBytes,
  preview = true,
  onPick,
  onRemove,
  busy = false,
  disabled = false,
}: PictureFieldProps): JSX.Element {
  const input = useRef<HTMLInputElement>(null);
  const labelId = useId();
  const helperId = useId();
  const [problem, setProblem] = useState<string | null>(null);
  const [opening, setOpening] = useState(false);
  const [source, setSource] = useState<PictureSource | null>(null);
  const [cropping, setCropping] = useState(false);
  // The pick being opened: a later one, or the field going away, makes an earlier one stale.
  const latest = useRef(0);
  useEffect(
    () => () => {
      latest.current += 1;
    },
    [],
  );
  useEffect(() => (source ? () => URL.revokeObjectURL(source.url) : undefined), [source]);
  const file = picture instanceof File ? picture : null;
  const fileUrl = useFileUrl(file);
  const src = file ? (fileUrl ?? undefined) : typeof picture === 'string' ? picture : undefined;
  const blocked = busy || disabled;

  /** Hands over what will really be uploaded, if the server will take it. */
  const hand = (next: File, moving: boolean) => {
    if (next.size <= maxBytes) onPick(next);
    else
      setProblem(
        moving
          ? `A moving picture can be ${inMegabytes(maxBytes)} at most.`
          : `The cropped picture is over ${inMegabytes(maxBytes)}. Zoom in and try again.`,
      );
  };

  const open = async (next: File) => {
    const pick = (latest.current += 1);
    setOpening(true);
    try {
      const opened = await openPicture(next);
      if (pick !== latest.current) {
        if (!(opened instanceof File)) URL.revokeObjectURL(opened.url);
        return;
      }
      if (opened instanceof File) hand(opened, true);
      else {
        setSource(opened);
        setCropping(true);
      }
    } catch {
      if (pick === latest.current) setProblem("Couldn't open that picture. Try another file.");
    }
    if (pick === latest.current) setOpening(false);
  };

  const picked = (event: ChangeEvent<HTMLInputElement>) => {
    const next = event.target.files?.[0];
    // The same file again must fire `change` next time.
    event.target.value = '';
    if (!next) return;
    const refused = checkPicture(next, PICTURE_INPUT_MAX_BYTES);
    setProblem(refused);
    if (refused === null) void open(next);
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
        {!preview ? null : shape === 'banner' ? (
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
            loading={busy || opening}
            // A disabled Button shows no spinner, and a save disables the whole field.
            disabled={disabled && !busy}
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
      {source !== null && (
        <PictureCrop
          key={source.url}
          open={cropping}
          source={source}
          shape={shape}
          noun={noun}
          onApply={(file) => {
            setCropping(false);
            hand(file, false);
          }}
          onCancel={() => setCropping(false)}
          onExited={() => setSource(null)}
        />
      )}
    </div>
  );
}
