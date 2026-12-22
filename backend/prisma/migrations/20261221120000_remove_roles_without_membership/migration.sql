-- A community role is only held by a member. Delete community role rows whose
-- user has no membership in that community. Instance role rows (no community)
-- are not touched.
DELETE FROM "UserRoles" AS ur
WHERE ur."communityId" IS NOT NULL
  AND ur."isInstanceRole" = false
  AND NOT EXISTS (
    SELECT 1 FROM "Membership" AS m
    WHERE m."userId" = ur."userId" AND m."communityId" = ur."communityId"
  );
