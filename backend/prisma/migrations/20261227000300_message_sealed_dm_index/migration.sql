-- CREATE INDEX CONCURRENTLY cannot run inside a transaction, so this migration
-- must stay a single statement. If the build is interrupted or fails, it leaves
-- an INVALID index behind and Prisma records the migration as failed. Drop that
-- index, tell Prisma the migration is rolled back, then deploy again:
--   DROP INDEX CONCURRENTLY IF EXISTS "Message_sealed_dm_sentAt_idx";
--   pnpm exec prisma migrate resolve --rolled-back 20261227000300_message_sealed_dm_index
--   pnpm run prisma:migrate
CREATE INDEX CONCURRENTLY "Message_sealed_dm_sentAt_idx" ON "Message"("directMessageGroupId", "sentAt" DESC, "id" DESC) WHERE "sealed" IS NOT NULL;
