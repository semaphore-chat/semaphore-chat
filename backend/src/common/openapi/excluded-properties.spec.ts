import { defaultMetadataStorage } from 'class-transformer/cjs/storage';
import { readdirSync, readFileSync } from 'fs';
import { join, resolve } from 'path';

/**
 * A property marked `@Exclude()` is never serialized, so the spec must not list
 * it (`@ApiHideProperty()`): a generated client treats a listed, required field
 * as present and fails to decode every reply that lacks it.
 */
function dtoFiles(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return dtoFiles(path);
    return /\.(dto|entity)\.ts$/.test(entry.name) ? [path] : [];
  });
}

describe('excluded properties and openapi.json', () => {
  it('lists no property that class-transformer never sends', () => {
    const { schemas } = (
      JSON.parse(
        readFileSync(resolve(__dirname, '../../../openapi.json'), 'utf8'),
      ) as {
        components: {
          schemas: Record<string, { properties?: Record<string, unknown> }>;
        };
      }
    ).components;

    const classes = dtoFiles(resolve(__dirname, '../..'))
      .flatMap((file) => Object.values(jest.requireActual<object>(file)))
      .filter((value): value is new () => unknown => {
        return typeof value === 'function';
      });

    let excluded = 0;
    const offenders = new Set<string>();
    for (const target of classes) {
      for (const {
        propertyName,
      } of defaultMetadataStorage.getExcludedMetadatas(target)) {
        excluded++;
        if (propertyName && schemas[target.name]?.properties?.[propertyName]) {
          offenders.add(`${target.name}.${propertyName}`);
        }
      }
    }

    // Guards against the walk finding nothing.
    expect(excluded).toBeGreaterThan(0);
    expect([...offenders].sort()).toEqual([]);
  });
});
