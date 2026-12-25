-- Accounts without a password, links to an OpenID Connect provider and its
-- settings (#287). Additive but for one dropped NOT NULL: no row changes, and
-- every existing account keeps its password.

-- AlterTable
ALTER TABLE "User" ALTER COLUMN "hashedPassword" DROP NOT NULL;

-- AlterTable
ALTER TABLE "InstanceSettings" ADD COLUMN     "passwordSignIn" BOOLEAN NOT NULL DEFAULT true;

-- CreateTable
CREATE TABLE "UserIdentity" (
    "id" TEXT NOT NULL,
    "userId" TEXT NOT NULL,
    "issuer" TEXT NOT NULL,
    "subject" TEXT NOT NULL,
    "label" TEXT,
    "provenWith" TEXT,
    "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "lastUsedAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,

    CONSTRAINT "UserIdentity_pkey" PRIMARY KEY ("id")
);

-- CreateTable
CREATE TABLE "OidcSettings" (
    "id" INTEGER NOT NULL DEFAULT 1,
    "enabled" BOOLEAN NOT NULL DEFAULT false,
    "issuerUrl" TEXT NOT NULL DEFAULT '',
    "issuer" TEXT,
    "clientId" TEXT NOT NULL DEFAULT '',
    "clientSecretEnc" TEXT,
    "scopes" TEXT NOT NULL DEFAULT 'openid email profile',
    "buttonText" TEXT NOT NULL DEFAULT 'Sign in with your provider',
    "autoRegister" BOOLEAN NOT NULL DEFAULT true,
    "autoLaunch" BOOLEAN NOT NULL DEFAULT false,
    "adminClaim" TEXT,
    "publicUrl" TEXT,
    "revision" INTEGER NOT NULL DEFAULT 0,
    "updatedAt" TIMESTAMP(3) NOT NULL,

    CONSTRAINT "OidcSettings_pkey" PRIMARY KEY ("id"),
    CONSTRAINT "OidcSettings_one_row" CHECK ("id" = 1)
);

-- CreateIndex
CREATE UNIQUE INDEX "UserIdentity_issuer_subject_key" ON "UserIdentity"("issuer", "subject");

-- CreateIndex
CREATE UNIQUE INDEX "UserIdentity_userId_issuer_key" ON "UserIdentity"("userId", "issuer");

-- AddForeignKey
ALTER TABLE "UserIdentity" ADD CONSTRAINT "UserIdentity_userId_fkey" FOREIGN KEY ("userId") REFERENCES "User"("id") ON DELETE CASCADE ON UPDATE CASCADE;
