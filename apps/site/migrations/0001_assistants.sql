-- One assistant per email: a server of its own that takes only `owner_key`.
CREATE TABLE assistants (
  id TEXT PRIMARY KEY,
  email TEXT NOT NULL UNIQUE,
  owner_key TEXT NOT NULL,
  -- pending, ready, failed or removing
  state TEXT NOT NULL,
  -- iroh:<endpoint id>, once the host started it
  address TEXT,
  error TEXT,
  created INTEGER NOT NULL,
  updated INTEGER NOT NULL
);
