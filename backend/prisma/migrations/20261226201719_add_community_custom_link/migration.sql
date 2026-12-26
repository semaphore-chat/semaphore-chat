-- CreateTable
CREATE TABLE "CommunityCustomLink" (
    "communityId" TEXT NOT NULL,
    "name" TEXT NOT NULL,
    "uses" INTEGER NOT NULL DEFAULT 0,
    "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" TIMESTAMP(3) NOT NULL,

    CONSTRAINT "CommunityCustomLink_pkey" PRIMARY KEY ("communityId")
);

-- CreateIndex
CREATE UNIQUE INDEX "CommunityCustomLink_name_key" ON "CommunityCustomLink"("name");

-- AddForeignKey
ALTER TABLE "CommunityCustomLink" ADD CONSTRAINT "CommunityCustomLink_communityId_fkey" FOREIGN KEY ("communityId") REFERENCES "Community"("id") ON DELETE CASCADE ON UPDATE CASCADE;
