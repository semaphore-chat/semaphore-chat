-- AlterTable
ALTER TABLE "EgressSession" ADD COLUMN "recording" TEXT NOT NULL DEFAULT 'composite';

-- CreateTable
CREATE TABLE "ReplayChunk" (
    "id" TEXT NOT NULL,
    "sessionId" TEXT NOT NULL,
    "seq" INTEGER NOT NULL,
    "filename" TEXT NOT NULL,
    "startSeconds" DOUBLE PRECISION NOT NULL,
    "durationSeconds" DOUBLE PRECISION,
    "width" INTEGER NOT NULL,
    "height" INTEGER NOT NULL,
    "hasAudio" BOOLEAN NOT NULL,
    "sync" TEXT NOT NULL,
    "epochSync" TEXT NOT NULL,
    "recovered" BOOLEAN NOT NULL DEFAULT false,
    "recorder" TEXT,
    "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,

    CONSTRAINT "ReplayChunk_pkey" PRIMARY KEY ("id")
);

-- CreateIndex
CREATE UNIQUE INDEX "ReplayChunk_sessionId_seq_key" ON "ReplayChunk"("sessionId", "seq");

-- AddForeignKey
ALTER TABLE "ReplayChunk" ADD CONSTRAINT "ReplayChunk_sessionId_fkey" FOREIGN KEY ("sessionId") REFERENCES "EgressSession"("id") ON DELETE CASCADE ON UPDATE CASCADE;
