-- NOTE: Prisma's diff also wants to DROP the generated Message."searchVector"
-- tsvector column and its GIN index, which schema.prisma cannot express (see
-- migration 20260307210420_restore_search_vector). That DROP has been manually
-- stripped from this migration; do not apply it.

-- AlterTable
ALTER TABLE "User" ADD COLUMN     "lastActiveAt" TIMESTAMP(3);

-- Data migration: last activity from the most recent existing session.
UPDATE "User" u SET "lastActiveAt" = s.at FROM (SELECT "userId", MAX("lastUsedAt") AS at FROM "RefreshToken" GROUP BY "userId") s WHERE s."userId" = u.id;
