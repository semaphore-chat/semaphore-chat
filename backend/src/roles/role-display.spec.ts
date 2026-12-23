import { plainToInstance } from 'class-transformer';
import { validateSync } from 'class-validator';
import { BadRequestException } from '@nestjs/common';
import { CreateRoleDto } from './dto/create-role.dto';
import { UpdateRoleDto } from './dto/update-role.dto';
import { fieldToStore } from './merge-actions.util';
import { assertNoDisplayFields } from './role.mapper';

describe('role colour and grouping', () => {
  const errors = (body: object, type = UpdateRoleDto) =>
    validateSync(plainToInstance(type, body)).map((e) => e.property);

  it.each(['#aabbcc', '#000000', '#FfFfFf', null])('accepts %p', (colour) => {
    expect(errors({ colour, baseColour: colour })).toEqual([]);
    expect(
      errors({ name: 'a', actions: ['READ_ROLE'], colour }, CreateRoleDto),
    ).toEqual([]);
  });

  it.each([
    '#fff',
    'red',
    '#12345g',
    'aabbcc',
    '#aabbccdd',
    '#aabbcc\n',
    ' #aabbcc',
    '',
    5,
    ['#aabbcc'],
  ])('refuses the colour %p', (colour) => {
    expect(errors({ colour })).toEqual(['colour']);
    expect(errors({ baseColour: colour })).toEqual(['baseColour']);
  });

  it('stores a colour in lower case', () => {
    expect(plainToInstance(UpdateRoleDto, { colour: '#ABCDEF' }).colour).toBe(
      '#abcdef',
    );
  });

  it.each([null, 'true', 1])('refuses hoist %p', (hoist) => {
    expect(errors({ hoist })).toEqual(['hoist']);
    expect(errors({ baseHoist: hoist })).toEqual(['baseHoist']);
    expect(
      errors({ name: 'a', actions: ['READ_ROLE'], hoist }, CreateRoleDto),
    ).toEqual(['hoist']);
  });

  it.each([
    ['sent without a base', null, undefined, '#111111', '#111111'],
    ['not sent', '#111111', '#222222', undefined, undefined],
    ['untouched by the editor', '#333333', '#111111', '#111111', undefined],
    ['changed by the editor only', '#111111', '#111111', null, null],
    ['changed to the same by both', '#222222', '#111111', '#222222', '#222222'],
  ])('%s', (_name, current, base, next, expected) => {
    expect(fieldToStore(current, base, next)).toBe(expected);
  });

  it('409s when both changed it differently', () => {
    expect(() => fieldToStore('#333333', '#111111', '#222222')).toThrow(
      'reload',
    );
  });

  it('refuses any of the fields on a role that has neither', () => {
    for (const dto of [
      { colour: null },
      { hoist: false },
      { baseColour: null },
      { baseHoist: false },
    ]) {
      expect(() => assertNoDisplayFields(dto)).toThrow(BadRequestException);
    }
    expect(() => assertNoDisplayFields({ name: 'x' })).not.toThrow();
  });
});
