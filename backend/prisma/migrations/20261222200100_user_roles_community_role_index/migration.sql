-- CREATE INDEX CONCURRENTLY cannot run inside a transaction, so this migration
-- must stay a single statement. If the build is interrupted or fails, it leaves
-- an INVALID index behind and Prisma records the migration as failed. Drop that
-- index, tell Prisma the migration is rolled back, then deploy again:
--   DROP INDEX CONCURRENTLY IF EXISTS "UserRoles_communityId_roleId_idx";
--   pnpm exec prisma migrate resolve --rolled-back 20261222200100_user_roles_community_role_index
--   pnpm run prisma:migrate
CREATE INDEX CONCURRENTLY "UserRoles_communityId_roleId_idx" ON "UserRoles"("communityId", "roleId");
