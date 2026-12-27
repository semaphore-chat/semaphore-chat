-- Apart from the migration that adds it, so the table isn't locked against
-- writes while every row is checked
ALTER TABLE "Message" VALIDATE CONSTRAINT "Message_sealed_check";
