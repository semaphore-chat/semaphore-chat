import { readdirSync, readFileSync } from 'fs';
import { join, relative } from 'path';

/** Messages are written in one place, so no path can skip a step. */
describe('who writes messages', () => {
  const src = join(__dirname, '../..');

  it('only message-insert.ts creates Message rows', () => {
    const writers = (readdirSync(src, { recursive: true }) as string[])
      .filter((file) => file.endsWith('.ts') && !file.endsWith('.spec.ts'))
      .filter((file) =>
        /\bmessage\s*\.\s*(create|createMany|upsert)\s*\(/.test(
          readFileSync(join(src, file), 'utf8'),
        ),
      )
      .map((file) => relative(src, join(src, file)));

    expect(writers).toEqual(['messages/posting/message-insert.ts']);
  });
});
