-- Named themes and one custom look per mode. All nullable and without a default: no existing row
-- changes, and the previous version keeps running on the migrated database.
ALTER TABLE "UserAppearanceSettings" ADD COLUMN     "customDark" JSONB,
ADD COLUMN     "customLight" JSONB,
ADD COLUMN     "darkTheme" TEXT,
ADD COLUMN     "lightTheme" TEXT;
