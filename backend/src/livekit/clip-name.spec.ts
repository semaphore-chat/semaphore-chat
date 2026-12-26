import { plainToInstance } from 'class-transformer';
import { validate } from 'class-validator';
import { clipFileName } from './clip-name';
import { CaptureReplayDto } from './dto/capture-replay.dto';
import { UpdateClipDto } from './dto/clip-library.dto';

const rename = async (name: unknown) => {
  const dto = plainToInstance(UpdateClipDto, { name });
  return { dto, errors: await validate(dto) };
};

describe('clip names', () => {
  it.each([
    ['Replay, Dec 25, 8:06 PM', 'Replay, Dec 25, 8.06 PM.mp4'],
    ['last-corner.mp4', 'last-corner.mp4'],
    ['a/b\\c<d>e"f|g?h*', 'a_b_c_d_e_f_g_h_.mp4'],
    ['..  ', 'replay.mp4'],
    ['../../etc/passwd', '_.._etc_passwd.mp4'],
    ['CON', '_CON.mp4'],
    ['top of the mountain', 'top of the mountain.mp4'],
  ])('files %j as %j', (name, file) => {
    expect(clipFileName(name)).toBe(file);
  });

  it('keeps a long file name within the file system limit', () => {
    const file = clipFileName('\u{1F600}'.repeat(100));
    expect(Buffer.byteLength(file)).toBeLessThanOrEqual(204);
    expect(file).toBe(`${'\u{1F600}'.repeat(50)}.mp4`);
  });

  it('trims a name and accepts one at the limit', async () => {
    expect((await rename('  boss  ')).dto.name).toBe('boss');
    expect((await rename('x'.repeat(100))).errors).toEqual([]);
  });

  it.each([
    '',
    '   ',
    'x'.repeat(101),
    'a\nb',
    'a\u0000b',
    'gpj\u202Eexe',
    42,
    null,
  ])('refuses %j as a new name', async (name) => {
    expect((await rename(name)).errors).toHaveLength(1);
  });

  it('takes a blank name at capture as none', async () => {
    const dto = plainToInstance(CaptureReplayDto, {
      durationMinutes: 1,
      destination: 'library',
      name: '  ',
    });
    expect(await validate(dto)).toEqual([]);
    expect(dto.name).toBeUndefined();
  });
});
