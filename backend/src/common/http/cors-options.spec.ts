import { buildCorsOptions } from './cors-options';

describe('buildCorsOptions', () => {
  it('lets page script read the search cursor and Retry-After', () => {
    expect(buildCorsOptions('https://chat.example').exposedHeaders).toEqual([
      'X-Continuation-Token',
      'Retry-After',
    ]);
  });

  it('allows the configured origins, trimmed', () => {
    expect(
      buildCorsOptions(' https://a.example , https://b.example').origin,
    ).toEqual(['https://a.example', 'https://b.example']);
  });
});
