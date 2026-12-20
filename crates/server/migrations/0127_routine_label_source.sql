-- Where a routine's name came from: typed by the user (never replaced),
-- pending (a stand-in until a model names it from its task), or generated.
-- label_tried_at holds back a retry after a failed naming.
ALTER TABLE crons ADD COLUMN label_source TEXT NOT NULL DEFAULT 'typed';
ALTER TABLE crons ADD COLUMN label_tried_at TIMESTAMPTZ;

-- Names cut from the task, by 0125 or by the apps, and the old "Reminder"
-- stand-in, are named by the model once the server starts.
UPDATE crons SET label_source = 'pending'
WHERE kind = 'prompt' AND group_id IS NULL AND btrim(prompt) <> '' AND (
    label IN ('', 'Reminder')
    OR label = btrim(left(btrim(split_part(btrim(prompt), E'\n', 1)), 40))
    OR label = left(prompt, 40)
    OR label = btrim(left(btrim(prompt), 40))
);

CREATE INDEX crons_label_pending ON crons (label_tried_at) WHERE label_source = 'pending';
