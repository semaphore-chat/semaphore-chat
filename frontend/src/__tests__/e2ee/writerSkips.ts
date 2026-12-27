/**
 * The good cases whose writer is not run, by name: they say no input, or their
 * record kind has no writer. A case that loses its input shows up here.
 */
export const WRITER_SKIPS: Readonly<Record<string, readonly string[]>> = {
  message: [
    'nulls and fields from the future',
    'a name with a path and control characters',
    'v written as 1.0',
    'v written as 1e0',
    'v with more digits than a number holds',
    'v given twice, the last one good',
    'a pair of surrogates',
    'a large finite number',
    '32 deep',
    'brackets in a string',
    'a size written as 5.0',
    'a size of -0',
    'the largest size, written with a fraction',
    'a field given twice, the last one counts',
  ],
  record: ['a timer, not built yet', 'a kind nobody has thought of'],
  note: [
    'fields from the future',
    'v written as 1.0',
    'v written as 1e0',
    'v with more digits than a number holds',
    'v given twice, the last one good',
    'a pair of surrogates',
    'a large finite number',
    '32 deep',
    'brackets in a string',
    'a number written as 5.0',
    'a number of -0',
    'a place written as 1.0',
    'a field given twice, the last one counts',
    'a list with its identity',
  ],
};
