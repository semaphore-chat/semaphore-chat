-- Replay records H.264 shares only through the replay recorder; the
-- composite (LiveKit egress) recording mode is gone.
ALTER TABLE "EgressSession" DROP COLUMN "recording";

-- New chunks are H.264/AAC; old VP8 rows keep their stored values.
ALTER TABLE "ReplayChunk" ALTER COLUMN "codec" SET DEFAULT 'h264',
ALTER COLUMN "audioCodec" SET DEFAULT 'aac';
