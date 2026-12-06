-- CreateTable
CREATE TABLE "UserDictionaryWord" (
    "id" TEXT NOT NULL,
    "userId" TEXT NOT NULL,
    "word" TEXT NOT NULL,
    "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,

    CONSTRAINT "UserDictionaryWord_pkey" PRIMARY KEY ("id")
);

-- CreateIndex
CREATE UNIQUE INDEX "UserDictionaryWord_userId_word_key" ON "UserDictionaryWord"("userId", "word");

-- AddForeignKey
ALTER TABLE "UserDictionaryWord" ADD CONSTRAINT "UserDictionaryWord_userId_fkey" FOREIGN KEY ("userId") REFERENCES "User"("id") ON DELETE CASCADE ON UPDATE CASCADE;
