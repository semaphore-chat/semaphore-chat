-- The new design becomes the default for everyone (#848 C5): the column's default is now true, and every
-- existing row is turned on, once (this migration runs once, so a user who turns it off afterwards stays off).
-- Safe while the previous version is still serving: it reads the column as it reads any other value, and
-- nothing about the column's type or nullability changes.
ALTER TABLE "UserAppearanceSettings" ALTER COLUMN "newDesign" SET DEFAULT true;

UPDATE "UserAppearanceSettings" SET "newDesign" = true WHERE "newDesign" = false;
