-- CreateEnum
CREATE TYPE "E2eeDeviceStatus" AS ENUM ('WAITING', 'LISTED', 'REMOVED', 'REPLACED');

-- AlterTable
ALTER TABLE "InstanceSettings" ADD COLUMN     "encryptedDms" BOOLEAN NOT NULL DEFAULT false;

-- CreateTable
CREATE TABLE "E2eeDeviceList" (
    "id" TEXT NOT NULL,
    "userId" TEXT NOT NULL,
    "generation" BIGINT NOT NULL,
    "entries" BYTEA NOT NULL,
    "number" BIGINT NOT NULL,
    "head" BYTEA NOT NULL,
    "identity" BYTEA NOT NULL,

    CONSTRAINT "E2eeDeviceList_pkey" PRIMARY KEY ("id")
);

-- CreateTable
CREATE TABLE "E2eeDevice" (
    "id" TEXT NOT NULL,
    "userId" TEXT NOT NULL,
    "role" INTEGER NOT NULL,
    "signKey" BYTEA NOT NULL,
    "sealKey" BYTEA NOT NULL,
    "consent" BYTEA,
    "status" "E2eeDeviceStatus" NOT NULL DEFAULT 'WAITING',
    "sessionId" TEXT,
    "lastUsedAt" TIMESTAMP(3),
    "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,

    CONSTRAINT "E2eeDevice_pkey" PRIMARY KEY ("userId","id")
);

-- CreateIndex
CREATE UNIQUE INDEX "E2eeDeviceList_userId_generation_key" ON "E2eeDeviceList"("userId", "generation");

-- CreateIndex
CREATE INDEX "E2eeDevice_userId_status_idx" ON "E2eeDevice"("userId", "status");

-- CreateIndex
CREATE INDEX "E2eeDevice_sessionId_idx" ON "E2eeDevice"("sessionId");

-- AddForeignKey
ALTER TABLE "E2eeDevice" ADD CONSTRAINT "E2eeDevice_userId_fkey" FOREIGN KEY ("userId") REFERENCES "User"("id") ON DELETE CASCADE ON UPDATE CASCADE;
