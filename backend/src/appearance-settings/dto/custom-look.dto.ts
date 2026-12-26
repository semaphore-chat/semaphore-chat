import { ApiProperty } from '@nestjs/swagger';
import { Transform } from 'class-transformer';
import { ValidateBy, ValidationOptions } from 'class-validator';
import { customTintRange, themeShades } from '@semaphore-chat/shared';

/** A person's own colors for one mode. */
export class CustomLookDto {
  @ApiProperty({
    type: String,
    pattern: '^#[0-9a-fA-F]{6}$',
    description: 'Background color; stored as lowercase #rrggbb',
  })
  base: string;

  @ApiProperty({
    type: String,
    pattern: '^#[0-9a-fA-F]{6}$',
    description: 'Accent color; stored as lowercase #rrggbb',
  })
  accent: string;

  @ApiProperty({
    type: Number,
    minimum: customTintRange[0],
    maximum: customTintRange[1],
    description: 'How strongly the base color tints the backgrounds',
  })
  tint: number;

  @ApiProperty({
    type: String,
    description: "One of the mode's background shades",
  })
  shade: string;
}

const COLOR = /^#[0-9a-fA-F]{6}$/;
export const CUSTOM_LOOK_KEYS = ['accent', 'base', 'shade', 'tint'];

function isCustomLook(value: unknown, mode: 'dark' | 'light'): boolean {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    return false;
  }
  const { base, accent, tint, shade } = value as Record<string, unknown>;
  return (
    Object.keys(value).sort().join() === CUSTOM_LOOK_KEYS.join() &&
    typeof base === 'string' &&
    COLOR.test(base) &&
    typeof accent === 'string' &&
    COLOR.test(accent) &&
    typeof tint === 'number' &&
    tint >= customTintRange[0] &&
    tint <= customTintRange[1] &&
    (themeShades[mode] as readonly unknown[]).includes(shade)
  );
}

/** `{base, accent, tint, shade}` and nothing else, with a shade of that mode. */
export function IsCustomLook(
  mode: 'dark' | 'light',
  options?: ValidationOptions,
): PropertyDecorator {
  return ValidateBy(
    {
      name: 'isCustomLook',
      validator: {
        validate: (value) => isCustomLook(value, mode),
        defaultMessage: (args) =>
          `${args?.property} must be {base, accent, tint, shade}: two #rrggbb colors, a tint from ${customTintRange[0]} to ${customTintRange[1]} and a ${mode} shade`,
      },
    },
    options,
  );
}

/** Lowercases the two colors; anything else passes through for the validator to judge. */
export function LowercaseLookColors(): PropertyDecorator {
  return Transform(({ value }: { value: unknown }) => {
    if (typeof value !== 'object' || value === null || Array.isArray(value)) {
      return value;
    }
    const look: Record<string, unknown> = { ...value };
    for (const key of ['base', 'accent']) {
      const color = look[key];
      if (typeof color === 'string') look[key] = color.toLowerCase();
    }
    return look;
  });
}
