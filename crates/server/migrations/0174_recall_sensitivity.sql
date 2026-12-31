-- How closely a memory must match before automatic recall includes it.
ALTER TABLE users ADD COLUMN recall_sensitivity TEXT NOT NULL DEFAULT 'balanced'
    CHECK (recall_sensitivity IN ('off', 'strict', 'balanced', 'broad'));
