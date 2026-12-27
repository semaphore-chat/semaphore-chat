-- CreateTable
CREATE TABLE "E2eeSendingKey" (
    "keyRef" BYTEA NOT NULL,
    "directMessageGroupId" TEXT NOT NULL,
    "userId" TEXT NOT NULL,
    "deviceId" TEXT NOT NULL,
    "header" BYTEA NOT NULL,
    "recordNumber" BIGINT NOT NULL,
    "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,

    CONSTRAINT "E2eeSendingKey_pkey" PRIMARY KEY ("keyRef")
);

-- CreateTable
CREATE TABLE "E2eeSealedKey" (
    "keyRef" BYTEA NOT NULL,
    "userId" TEXT NOT NULL,
    "deviceId" TEXT NOT NULL,
    "sealed" BYTEA NOT NULL,

    CONSTRAINT "E2eeSealedKey_pkey" PRIMARY KEY ("keyRef","userId","deviceId")
);

-- CreateTable
CREATE TABLE "E2eeHandover" (
    "userId" TEXT NOT NULL,
    "deviceId" TEXT NOT NULL,
    "note" BYTEA NOT NULL,
    "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,

    CONSTRAINT "E2eeHandover_pkey" PRIMARY KEY ("userId","deviceId")
);

-- CreateTable
CREATE TABLE "DmEncryptionChange" (
    "directMessageGroupId" TEXT NOT NULL,
    "number" BIGINT NOT NULL,
    "kind" INTEGER NOT NULL,
    "bytes" BYTEA NOT NULL,
    "hash" BYTEA NOT NULL,
    "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,

    CONSTRAINT "DmEncryptionChange_pkey" PRIMARY KEY ("directMessageGroupId","number")
);

-- CreateIndex
CREATE INDEX "E2eeSendingKey_directMessageGroupId_userId_deviceId_createdAt_idx" ON "E2eeSendingKey"("directMessageGroupId", "userId", "deviceId", "createdAt");

-- CreateIndex
CREATE INDEX "E2eeSealedKey_userId_deviceId_idx" ON "E2eeSealedKey"("userId", "deviceId");

-- AddForeignKey
ALTER TABLE "E2eeSendingKey" ADD CONSTRAINT "E2eeSendingKey_directMessageGroupId_fkey" FOREIGN KEY ("directMessageGroupId") REFERENCES "DirectMessageGroup"("id") ON DELETE CASCADE ON UPDATE CASCADE;

-- AddForeignKey
ALTER TABLE "E2eeSealedKey" ADD CONSTRAINT "E2eeSealedKey_keyRef_fkey" FOREIGN KEY ("keyRef") REFERENCES "E2eeSendingKey"("keyRef") ON DELETE CASCADE ON UPDATE CASCADE;

-- AddForeignKey
ALTER TABLE "E2eeSealedKey" ADD CONSTRAINT "E2eeSealedKey_userId_fkey" FOREIGN KEY ("userId") REFERENCES "User"("id") ON DELETE CASCADE ON UPDATE CASCADE;

-- AddForeignKey
ALTER TABLE "E2eeHandover" ADD CONSTRAINT "E2eeHandover_userId_fkey" FOREIGN KEY ("userId") REFERENCES "User"("id") ON DELETE CASCADE ON UPDATE CASCADE;

-- AddForeignKey
ALTER TABLE "DmEncryptionChange" ADD CONSTRAINT "DmEncryptionChange_directMessageGroupId_fkey" FOREIGN KEY ("directMessageGroupId") REFERENCES "DirectMessageGroup"("id") ON DELETE CASCADE ON UPDATE CASCADE;
