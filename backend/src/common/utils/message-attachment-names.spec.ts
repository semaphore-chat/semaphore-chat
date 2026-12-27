import { readdirSync, readFileSync } from 'fs';
import { join, relative } from 'path';

/**
 * Every place that names MESSAGE_ATTACHMENT also decides what
 * ENCRYPTED_ATTACHMENT does there. A new one must be listed (and decided)
 * here.
 */
describe('places that name MESSAGE_ATTACHMENT', () => {
  const backend = join(__dirname, '../../..');
  const files = [
    ...(readdirSync(join(backend, 'src'), { recursive: true }) as string[])
      .filter((file) => file.endsWith('.ts') && !file.endsWith('.spec.ts'))
      .map((file) => join('src', file)),
    'prisma/schema.prisma',
    ...(
      readdirSync(join(backend, 'prisma/migrations'), {
        recursive: true,
      }) as string[]
    )
      .filter((file) => file.endsWith('.sql'))
      .map((file) => join('prisma/migrations', file)),
  ]
    .filter((file) =>
      readFileSync(join(backend, file), 'utf8').includes('MESSAGE_ATTACHMENT'),
    )
    .map((file) => relative(backend, join(backend, file)))
    .sort();

  it('is the known list', () => {
    expect(files).toEqual([
      'prisma/migrations/0001_init/migration.sql',
      'prisma/migrations/20260301222935_add_foreign_key_constraints/migration.sql',
      'prisma/schema.prisma',
      'src/common/enums/swagger-enums.ts',
      'src/common/utils/attachable-files.utils.ts',
      'src/common/utils/file-release.utils.ts',
      'src/file-upload/file-upload.service.ts',
      'src/file-upload/validators/resource-type-file.validator.ts',
      'src/file/file-access/file-access.guard.ts',
      'src/test-utils/factories/file.factory.ts',
    ]);
  });
});
