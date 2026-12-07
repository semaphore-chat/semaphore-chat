-- AlterTable
ALTER TABLE "EgressSession" ADD COLUMN "videoCodec" TEXT;

-- AlterTable
ALTER TABLE "ReplayChunk" ADD COLUMN "codec" TEXT NOT NULL DEFAULT 'vp8',
ADD COLUMN "audioCodec" TEXT NOT NULL DEFAULT 'opus',
ADD COLUMN "spsHash" TEXT;
