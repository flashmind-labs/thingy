-- What a dashboard is drawn from. The page or the OpenUI source lives in the
-- dashboard's folder; `source` keeps the last OpenUI source that was valid.
ALTER TABLE dashboards ADD COLUMN IF NOT EXISTS format TEXT NOT NULL DEFAULT 'openui';
-- The read-only queries an HTML dashboard may ask for, by name.
ALTER TABLE dashboards ADD COLUMN IF NOT EXISTS queries JSONB NOT NULL DEFAULT '[]';
