-- An assistant no longer starts with its owner's app key: the first app that
-- connects with its address owns it.
CREATE TABLE assistants_new (
  id TEXT PRIMARY KEY,
  email TEXT NOT NULL UNIQUE,
  -- pending, ready, failed or removing
  state TEXT NOT NULL,
  -- iroh:<endpoint id>, once the host started it
  address TEXT,
  error TEXT,
  created INTEGER NOT NULL,
  updated INTEGER NOT NULL
);
INSERT INTO assistants_new (id, email, state, address, error, created, updated)
  SELECT id, email, state, address, error, created, updated FROM assistants;
DROP TABLE assistants;
ALTER TABLE assistants_new RENAME TO assistants;
