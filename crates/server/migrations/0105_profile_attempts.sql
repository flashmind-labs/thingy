-- When a profile read last started, so a restart or a failed read waits a day
-- instead of starting over.
ALTER TABLE profile_reads ADD COLUMN attempted_at TIMESTAMPTZ;

-- When a note was condensed into memories, so each note is condensed once.
-- Notes saved before this were condensed by the reads that saved them.
ALTER TABLE profile_notes ADD COLUMN condensed_at TIMESTAMPTZ;
UPDATE profile_notes SET condensed_at = now();
