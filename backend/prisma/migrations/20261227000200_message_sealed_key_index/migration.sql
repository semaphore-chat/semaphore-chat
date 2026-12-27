-- CREATE INDEX CONCURRENTLY cannot run inside a transaction, so this migration
-- must stay a single statement. If the build is interrupted or fails, it leaves
-- an INVALID index behind and Prisma records the migration as failed. Drop that
-- index, tell Prisma the migration is rolled back, then deploy again:
--   DROP INDEX CONCURRENTLY IF EXISTS "Message_sealedKeyRef_idx";
--   pnpm exec prisma migrate resolve --rolled-back 20261227000200_message_sealed_key_index
--   pnpm run prisma:migrate
CREATE INDEX CONCURRENTLY "Message_sealedKeyRef_idx" ON "Message"("sealedKeyRef");
