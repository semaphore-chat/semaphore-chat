-- The default largest upload goes from 500 MB to 1 GB. A row still holding the
-- old default follows it; any other value is an admin's own choice and stays.
ALTER TABLE "InstanceSettings" ALTER COLUMN "maxFileSizeBytes" SET DEFAULT 1073741824;

UPDATE "InstanceSettings" SET "maxFileSizeBytes" = 1073741824 WHERE "maxFileSizeBytes" = 524288000;
