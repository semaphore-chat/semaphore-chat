-- Both columns are metadata-only changes (nullable, or a constant default), so
-- servers still running the old version keep inserting roles during a rollout.
ALTER TABLE "Role" ADD COLUMN "colour" TEXT,
ADD COLUMN "hoist" BOOLEAN NOT NULL DEFAULT false;

-- Every client groups members under any community role but the default Member
-- one: keep that for the roles that exist.
UPDATE "Role" SET "hoist" = true
WHERE "communityId" IS NOT NULL AND NOT ("isDefault" AND "name" = 'Member');
