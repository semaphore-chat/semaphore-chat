import { readdirSync, readFileSync } from 'fs';
import { join, relative } from 'path';

/** Messages are written in one place, so no path can skip a step. */
describe('who writes messages', () => {
  const src = join(__dirname, '../..');

  const filesMatching = (pattern: RegExp) =>
    (readdirSync(src, { recursive: true }) as string[])
      .filter((file) => file.endsWith('.ts') && !file.endsWith('.spec.ts'))
      .filter((file) => pattern.test(readFileSync(join(src, file), 'utf8')))
      .map((file) => relative(src, join(src, file)))
      .sort();

  it('only message-insert.ts creates Message rows', () => {
    expect(
      filesMatching(/\bmessage\s*\.\s*(create|createMany|upsert)\s*\(/),
    ).toEqual(['messages/posting/message-insert.ts']);
  });

  // The post service refuses readable text in an encrypted chat, under the
  // chat's lock; onboarding writes to a channel only. A new caller must do the
  // same, or write to no DM.
  it('knows every caller of insertMessage', () => {
    expect(filesMatching(/(?<!function )\binsertMessage\(/)).toEqual([
      'messages/posting/message-post.service.ts',
      'onboarding/onboarding.service.ts',
    ]);
  });

  // Each refuses a change to an encrypted chat, or changes no content
  it('knows every place that writes spans', () => {
    expect(
      filesMatching(/\bmessageSpan\s*\.\s*(create|update|upsert)/),
    ).toEqual(['messages/messages.service.ts']);
  });
});
