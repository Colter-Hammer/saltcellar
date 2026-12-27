-- The stored classifier model and the runs of the job that retrains it
-- (docs/spec/m3-categorization-review.md#6-classifier-suggestions-only).
-- Shipped migrations are never edited (scripts/migrations.py): change the schema with a new one.

CREATE TABLE classifier_runs (
  id           INTEGER PRIMARY KEY,
  trigger      TEXT NOT NULL CHECK (trigger IN ('nightly','review')),
  started_at   TEXT NOT NULL,
  finished_at  TEXT,                       -- NULL while it runs
  examples     INTEGER,                    -- transactions learned from; NULL unless it worked
  error_code   TEXT CHECK (error_code IN ('database','crashed','interrupted'))
) STRICT;
CREATE INDEX idx_classifier_runs_started ON classifier_runs(started_at);

-- At most one: the newest that trained. A failed run leaves it; one that finds too little to learn
-- from deletes it.
CREATE TABLE classifier_model (
  id          INTEGER PRIMARY KEY CHECK (id = 1),
  model       BLOB NOT NULL,               -- domain::classifier's own versioned bytes
  trained_at  TEXT NOT NULL
) STRICT;
