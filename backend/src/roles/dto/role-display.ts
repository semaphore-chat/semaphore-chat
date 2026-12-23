import { applyDecorators } from '@nestjs/common';
import { ApiPropertyOptional } from '@nestjs/swagger';
import { Transform } from 'class-transformer';
import { IsBoolean, IsOptional, Matches, ValidateIf } from 'class-validator';

const COLOUR = /^#[0-9a-fA-F]{6}$/;

/** An optional role colour: #rrggbb (stored lower case) or null. */
export function IsRoleColour(description: string) {
  return applyDecorators(
    ApiPropertyOptional({
      type: String,
      nullable: true,
      pattern: COLOUR.source,
      description,
    }),
    Transform(({ value }: { value: unknown }) =>
      typeof value === 'string' ? value.toLowerCase() : value,
    ),
    IsOptional(),
    Matches(COLOUR, { message: '$property must be #rrggbb or null' }),
  );
}

/** An optional flag that, unlike with IsOptional, refuses null. */
export function IsRoleHoist(description: string) {
  return applyDecorators(
    ApiPropertyOptional({ description }),
    ValidateIf((_, value) => value !== undefined),
    IsBoolean(),
  );
}
