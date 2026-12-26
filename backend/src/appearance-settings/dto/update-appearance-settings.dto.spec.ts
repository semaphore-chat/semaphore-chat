import { validate } from 'class-validator';
import { plainToInstance } from 'class-transformer';
import { UpdateAppearanceSettingsDto } from './update-appearance-settings.dto';

describe('UpdateAppearanceSettingsDto', () => {
  function createDto(
    partial: Partial<UpdateAppearanceSettingsDto>,
  ): UpdateAppearanceSettingsDto {
    return plainToInstance(UpdateAppearanceSettingsDto, partial);
  }

  it('should accept "balanced" as a valid intensity', async () => {
    const dto = createDto({ intensity: 'balanced' });
    const errors = await validate(dto);
    expect(errors).toHaveLength(0);
  });

  it('should accept "minimal" as a valid intensity', async () => {
    const dto = createDto({ intensity: 'minimal' });
    const errors = await validate(dto);
    expect(errors).toHaveLength(0);
  });

  it('should accept "vibrant" as a valid intensity', async () => {
    const dto = createDto({ intensity: 'vibrant' });
    const errors = await validate(dto);
    expect(errors).toHaveLength(0);
  });

  it('should reject "subtle" as an intensity value', async () => {
    const dto = createDto({ intensity: 'subtle' });
    const errors = await validate(dto);
    expect(errors).toHaveLength(1);
    expect(errors[0].property).toBe('intensity');
  });

  it('should reject other invalid intensity values', async () => {
    const invalidValues = ['bold', 'extreme', 'none', ''];

    for (const value of invalidValues) {
      const dto = createDto({ intensity: value });
      const errors = await validate(dto);
      expect(errors).toHaveLength(1);
      expect(errors[0].property).toBe('intensity');
    }
  });

  it('should pass validation with an empty object (all fields optional)', async () => {
    const dto = createDto({});
    const errors = await validate(dto);
    expect(errors).toHaveLength(0);
  });

  it('should accept a lowercase #rrggbb baseColor', async () => {
    const dto = createDto({ baseColor: '#8e75ff' });
    const errors = await validate(dto);
    expect(errors).toHaveLength(0);
    expect(dto.baseColor).toBe('#8e75ff');
  });

  it('should lowercase an uppercase baseColor', async () => {
    const dto = createDto({ baseColor: '#8E75FF' });
    const errors = await validate(dto);
    expect(errors).toHaveLength(0);
    expect(dto.baseColor).toBe('#8e75ff');
  });

  it('should reject a baseColor that is not #rrggbb', async () => {
    const invalidValues = [
      '#8e75f',
      '#8e75fff',
      '8e75ff',
      'purple',
      '#8e75fg',
      '',
    ];

    for (const value of invalidValues) {
      const dto = createDto({ baseColor: value });
      const errors = await validate(dto);
      expect(errors).toHaveLength(1);
      expect(errors[0].property).toBe('baseColor');
    }
  });

  it('should reject null for every field instead of passing it through', async () => {
    const properties = [
      'themeMode',
      'accentColor',
      'intensity',
      'baseColor',
      'matchSystem',
      'loadRemoteContent',
    ] as const;

    for (const property of properties) {
      const dto = plainToInstance(UpdateAppearanceSettingsDto, {
        [property]: null,
      });
      const errors = await validate(dto);
      expect(errors).toHaveLength(1);
      expect(errors[0].property).toBe(property);
    }
  });

  it('should accept boolean matchSystem and loadRemoteContent', async () => {
    const dto = createDto({
      matchSystem: true,
      loadRemoteContent: false,
    });
    const errors = await validate(dto);
    expect(errors).toHaveLength(0);
  });

  it('should reject non-boolean matchSystem and loadRemoteContent', async () => {
    for (const property of ['matchSystem', 'loadRemoteContent'] as const) {
      for (const value of ['true', 1, 'yes']) {
        const dto = plainToInstance(UpdateAppearanceSettingsDto, {
          [property]: value,
        });
        const errors = await validate(dto);
        expect(errors).toHaveLength(1);
        expect(errors[0].property).toBe(property);
      }
    }
  });

  describe('themes', () => {
    const look = {
      base: '#101010',
      accent: '#ff8800',
      tint: 2.5,
      shade: 'normal',
    };
    const check = (body: Record<string, unknown>) =>
      validate(plainToInstance(UpdateAppearanceSettingsDto, body));

    it('accepts well-formed ids, unknown ones and null', async () => {
      for (const id of ['blue-hour', 'a', 'from-the-future-2', null]) {
        expect(await check({ darkTheme: id, lightTheme: id })).toHaveLength(0);
      }
    });

    it('refuses malformed ids', async () => {
      for (const id of ['', 'Blue', '2x', '-a', 'a_b', 'a'.repeat(33), 3]) {
        expect(await check({ darkTheme: id })).toHaveLength(1);
        expect(await check({ lightTheme: id })).toHaveLength(1);
      }
    });

    it('accepts a custom look, lowercasing its colors', async () => {
      const dto = plainToInstance(UpdateAppearanceSettingsDto, {
        customDark: { ...look, base: '#ABCDEF', shade: 'black', tint: 6 },
        customLight: { ...look, shade: 'white', tint: 1 },
      });
      expect(await validate(dto)).toHaveLength(0);
      expect(dto.customDark?.base).toBe('#abcdef');
      expect(await check({ customDark: null, customLight: null })).toHaveLength(
        0,
      );
    });

    it.each([
      ['a bad color', { ...look, base: 'red' }],
      ['a bad accent', { ...look, accent: '#12345' }],
      ['tint below 1', { ...look, tint: 0.9 }],
      ['tint above 6', { ...look, tint: 6.1 }],
      ['NaN tint', { ...look, tint: NaN }],
      ['infinite tint', { ...look, tint: Infinity }],
      ['a text tint', { ...look, tint: '2' }],
      ['a light shade', { ...look, shade: 'paper' }],
      ['a missing key', { base: '#101010', accent: '#ff8800', tint: 2 }],
      ['an unknown key', { ...look, frame: '#000000' }],
      ['an array', [look]],
      ['a string', 'deep'],
    ])('refuses a custom look with %s', async (_, value) => {
      const errors = await check({ customDark: value });
      expect(errors.map((e) => e.property)).toEqual(['customDark']);
    });

    it('refuses null for the own color fields', async () => {
      expect(await check({ customBaseColor: null })).toHaveLength(1);
      expect(await check({ customIntensity: null })).toHaveLength(1);
    });
  });
});
