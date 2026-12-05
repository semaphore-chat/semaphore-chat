-- AlterTable
ALTER TABLE "EgressSession" ADD COLUMN "recording" TEXT NOT NULL DEFAULT 'composite';

-- CreateTable
CREATE TABLE "ReplayChunk" (
    "id" TEXT NOT NULL,
    "sessionId" TEXT NOT NULL,
    "kind" TEXT NOT NULL,
    "seq" INTEGER NOT NULL,
    "egressId" TEXT NOT NULL,
    "trackId" TEXT NOT NULL,
    "filename" TEXT NOT NULL,
    "status" TEXT NOT NULL,
    "startedAtNs" BIGINT,
    "endedAt" TIMESTAMP(3),
    "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" TIMESTAMP(3) NOT NULL,

    CONSTRAINT "ReplayChunk_pkey" PRIMARY KEY ("id")
);

-- CreateIndex
CREATE UNIQUE INDEX "ReplayChunk_egressId_key" ON "ReplayChunk"("egressId");

-- CreateIndex
CREATE INDEX "ReplayChunk_sessionId_status_idx" ON "ReplayChunk"("sessionId", "status");

-- CreateIndex
CREATE UNIQUE INDEX "ReplayChunk_sessionId_kind_seq_key" ON "ReplayChunk"("sessionId", "kind", "seq");

-- AddForeignKey
ALTER TABLE "ReplayChunk" ADD CONSTRAINT "ReplayChunk_sessionId_fkey" FOREIGN KEY ("sessionId") REFERENCES "EgressSession"("id") ON DELETE CASCADE ON UPDATE CASCADE;
