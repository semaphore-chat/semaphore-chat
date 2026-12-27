-- CreateTable
CREATE TABLE "MessageSealedReaction" (
    "messageId" TEXT NOT NULL,
    "userId" TEXT NOT NULL,
    "sealed" BYTEA NOT NULL,
    "keyRef" BYTEA NOT NULL,
    "revision" INTEGER NOT NULL,
    "updatedAt" TIMESTAMP(3) NOT NULL,

    CONSTRAINT "MessageSealedReaction_pkey" PRIMARY KEY ("messageId","userId")
);

-- CreateIndex
CREATE INDEX "MessageSealedReaction_userId_idx" ON "MessageSealedReaction"("userId");

-- CreateIndex
CREATE INDEX "MessageSealedReaction_keyRef_idx" ON "MessageSealedReaction"("keyRef");

-- AddForeignKey
ALTER TABLE "MessageSealedReaction" ADD CONSTRAINT "MessageSealedReaction_messageId_fkey" FOREIGN KEY ("messageId") REFERENCES "Message"("id") ON DELETE CASCADE ON UPDATE CASCADE;

-- AddForeignKey
ALTER TABLE "MessageSealedReaction" ADD CONSTRAINT "MessageSealedReaction_userId_fkey" FOREIGN KEY ("userId") REFERENCES "User"("id") ON DELETE CASCADE ON UPDATE CASCADE;
