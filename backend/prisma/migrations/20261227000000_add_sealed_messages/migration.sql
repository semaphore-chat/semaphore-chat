-- AlterTable
ALTER TABLE "Message" ADD COLUMN     "sealed" BYTEA,
ADD COLUMN     "sealedKeyRef" BYTEA,
ADD COLUMN     "sealedRevision" INTEGER;

-- Nothing wrote DmEncryptionChange before this migration, so it is empty
ALTER TABLE "DmEncryptionChange" ADD COLUMN     "userId" TEXT NOT NULL,
ADD COLUMN     "encrypted" BOOLEAN NOT NULL;

-- A sealed row has all three columns, is in a DM and holds no readable text.
-- NOT VALID: adding it doesn't read the table; the next migration does that
-- without blocking writes.
ALTER TABLE "Message" ADD CONSTRAINT "Message_sealed_check" CHECK (
  ("sealed" IS NULL AND "sealedKeyRef" IS NULL AND "sealedRevision" IS NULL)
  OR (
    "sealed" IS NOT NULL AND "sealedKeyRef" IS NOT NULL AND "sealedRevision" IS NOT NULL
    AND "directMessageGroupId" IS NOT NULL
    AND "searchText" IS NULL AND "linkPreviews" IS NULL
  )
) NOT VALID;

-- Spans are in their own table, so the rule for them is a pair of triggers
CREATE FUNCTION "refuse_span_of_sealed_message"() RETURNS trigger AS $$
BEGIN
  IF EXISTS (SELECT 1 FROM "Message" WHERE "id" = NEW."messageId" AND "sealed" IS NOT NULL) THEN
    RAISE EXCEPTION 'a sealed message has no spans' USING ERRCODE = 'check_violation';
  END IF;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER "MessageSpan_not_sealed"
  BEFORE INSERT OR UPDATE OF "messageId" ON "MessageSpan"
  FOR EACH ROW EXECUTE FUNCTION "refuse_span_of_sealed_message"();

CREATE FUNCTION "refuse_sealing_message_with_spans"() RETURNS trigger AS $$
BEGIN
  IF EXISTS (SELECT 1 FROM "MessageSpan" WHERE "messageId" = NEW."id") THEN
    RAISE EXCEPTION 'a sealed message has no spans' USING ERRCODE = 'check_violation';
  END IF;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER "Message_sealed_without_spans"
  BEFORE UPDATE OF "sealed" ON "Message"
  FOR EACH ROW WHEN (NEW."sealed" IS NOT NULL)
  EXECUTE FUNCTION "refuse_sealing_message_with_spans"();
