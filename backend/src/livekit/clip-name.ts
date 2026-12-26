import { applyDecorators } from '@nestjs/common';
import { ApiPropertyOptional } from '@nestjs/swagger';
import { Transform } from 'class-transformer';
import {
  IsString,
  MaxLength,
  MinLength,
  ValidateBy,
  ValidateIf,
} from 'class-validator';
import { CLIP_NAME_MAX_LENGTH } from '@semaphore-chat/shared';
import { stripBidiControls } from '@/common/utils/bidi.utils';

/** Control characters, line breaks and unpaired surrogates. */
const UNPRINTABLE = /[\p{Cc}\p{Cs}\p{Zl}\p{Zp}]/u;
/** UTF-8 bytes of a file name before ".mp4": file systems stop at 255. */
const FILE_STEM_MAX_BYTES = 200;
const WINDOWS_RESERVED = /^(con|prn|aux|nul|com\d|lpt\d)(\.|$)/i;

/**
 * The `name` field of a clip request: trimmed, 1 to CLIP_NAME_MAX_LENGTH
 * characters, no control or bidi characters. With `blankIsAbsent` an empty
 * name is no name; otherwise it is refused.
 */
export function ClipNameField({ blankIsAbsent = false } = {}) {
  return applyDecorators(
    ApiPropertyOptional({ type: String, maxLength: CLIP_NAME_MAX_LENGTH }),
    Transform(({ value }: { value: unknown }) => {
      if (typeof value !== 'string') return value;
      const name = value.trim();
      return blankIsAbsent && name === '' ? undefined : name;
    }),
    ValidateIf((_, value) => value !== undefined),
    IsString(),
    MinLength(1, { message: 'name must not be empty' }),
    MaxLength(CLIP_NAME_MAX_LENGTH),
    ValidateBy({
      name: 'isClipName',
      validator: {
        validate: (value: unknown) =>
          typeof value === 'string' &&
          !UNPRINTABLE.test(value) &&
          stripBidiControls(value) === value,
        defaultMessage: () => 'name contains characters that are not allowed',
      },
    }),
  );
}

/**
 * The file name a named clip is downloaded and posted as: safe on every
 * platform (no path or reserved characters), with ".mp4".
 */
export function clipFileName(name: string): string {
  const cleaned = name
    .replace(/\.mp4$/i, '')
    .replace(/:/g, '.')
    .replace(/[<>"/\\|?*]/g, '_')
    .replace(/^[.\s]+|[.\s]+$/g, '');
  let stem = '';
  let bytes = 0;
  for (const character of cleaned) {
    bytes += Buffer.byteLength(character);
    if (bytes > FILE_STEM_MAX_BYTES) break;
    stem += character;
  }
  if (WINDOWS_RESERVED.test(stem)) stem = `_${stem}`;
  return `${stem || 'replay'}.mp4`;
}
