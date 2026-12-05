-- Data migration: blocking someone now ends any friendship and clears any pending friend request between the two
-- (UserService.blockUser). Apply that to blocks made before: delete every Friendship row, accepted or pending, in
-- either direction, between two users where either has blocked the other. No schema change.
DELETE FROM "Friendship" AS f
WHERE EXISTS (
    SELECT 1
    FROM "UserBlock" AS b
    WHERE (b."blockerId" = f."userAId" AND b."blockedId" = f."userBId")
       OR (b."blockerId" = f."userBId" AND b."blockedId" = f."userAId")
);
