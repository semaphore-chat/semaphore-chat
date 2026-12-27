-- CreateTable
CREATE TABLE "EntranceSound" (
    "userId" TEXT NOT NULL,
    "communityId" TEXT NOT NULL,
    "soundId" TEXT,
    "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" TIMESTAMP(3) NOT NULL,

    CONSTRAINT "EntranceSound_pkey" PRIMARY KEY ("userId","communityId")
);

-- CreateIndex
CREATE INDEX "EntranceSound_soundId_idx" ON "EntranceSound"("soundId");

-- AddForeignKey
ALTER TABLE "EntranceSound" ADD CONSTRAINT "EntranceSound_userId_communityId_fkey" FOREIGN KEY ("userId", "communityId") REFERENCES "Membership"("userId", "communityId") ON DELETE CASCADE ON UPDATE CASCADE;

-- AddForeignKey
ALTER TABLE "EntranceSound" ADD CONSTRAINT "EntranceSound_soundId_fkey" FOREIGN KEY ("soundId") REFERENCES "SoundboardSound"("id") ON DELETE SET NULL ON UPDATE CASCADE;
