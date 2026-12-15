-- A turn's reasoning in pieces, each with the id of the message it comes
-- right before (0 after all of them), as `[{"before": 12, "text": "..."}]`.
ALTER TABLE turns ADD COLUMN thoughts JSONB NOT NULL DEFAULT '[]';
