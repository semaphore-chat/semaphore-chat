import { parseRange, previewParts } from './replay-preview-response';
import type { Extent } from './replay-virtual-mp4';

describe('parseRange', () => {
  it.each([
    ['bytes=0-0', { start: 0, end: 0 }],
    ['bytes=10-19', { start: 10, end: 19 }],
    ['bytes=90-500', { start: 90, end: 99 }],
    ['bytes=40-', { start: 40, end: 99 }],
    ['bytes=-10', { start: 90, end: 99 }],
    ['bytes=-500', { start: 0, end: 99 }],
    ['bytes=100-', 'unsatisfiable'],
    ['bytes=200-300', 'unsatisfiable'],
    ['bytes=-0', 'unsatisfiable'],
    [undefined, null],
    ['bytes=-', null],
    ['bytes=20-10', null],
    ['bytes=0-1,4-5', null],
    ['items=0-1', null],
    ['bytes=a-b', null],
  ])('%s of 100 bytes', (header, expected) => {
    expect(parseRange(header, 100)).toEqual(expected);
  });
});

describe('previewParts', () => {
  // Head 0-9, chunk a 10-19, two given bytes 20-21, chunk b 22-31
  const layout: Extent[] = [
    { at: 10, length: 10, file: 'a', from: 100 },
    { at: 20, length: 2, bytes: Buffer.from('xy').toString('base64') },
    { at: 22, length: 10, file: 'b', from: 0 },
  ];
  const parts = (start: number, end: number) =>
    previewParts('/s', layout, 32, start, end);

  it('covers the whole file', () => {
    expect(parts(0, 31)).toEqual([
      { file: '/s/preview.head', from: 0, length: 10 },
      { file: '/s/a', from: 100, length: 10 },
      Buffer.from('xy'),
      { file: '/s/b', from: 0, length: 10 },
    ]);
  });

  it.each([
    [0, 0, [{ file: '/s/preview.head', from: 0, length: 1 }]],
    [10, 10, [{ file: '/s/a', from: 100, length: 1 }]],
    [19, 19, [{ file: '/s/a', from: 109, length: 1 }]],
    [21, 21, [Buffer.from('y')]],
    [31, 31, [{ file: '/s/b', from: 9, length: 1 }]],
    [
      8,
      11,
      [
        { file: '/s/preview.head', from: 8, length: 2 },
        { file: '/s/a', from: 100, length: 2 },
      ],
    ],
    [21, 23, [Buffer.from('y'), { file: '/s/b', from: 0, length: 2 }]],
  ])('bytes %i-%i', (start, end, expected) => {
    expect(parts(start, end)).toEqual(expected);
  });

  it.each(['../x', 'a/b', '..', '.', '', '/etc/passwd'])(
    'refuses the file name %j',
    (file) => {
      expect(() =>
        previewParts('/s', [{ at: 0, length: 4, file, from: 0 }], 4, 0, 3),
      ).toThrow(/bad file name/);
    },
  );
});
