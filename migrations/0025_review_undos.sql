-- What a waiting row was before a person categorized or split it, so Review's Undo puts it back
-- exactly (docs/spec/m3-categorization-review.md#review).
-- Shipped migrations are never edited (scripts/migrations.py): change the schema with a new one.

CREATE TABLE review_undos (
  transaction_id       INTEGER PRIMARY KEY REFERENCES transactions(id) ON DELETE CASCADE,
  previous_by          TEXT,               -- categorized_by
  previous_reason      TEXT,               -- categorization_reason
  previous_updated_at  TEXT NOT NULL,
  previous_updated_by  INTEGER REFERENCES users(id),
  user_id              INTEGER NOT NULL REFERENCES users(id), -- who decided, and may undo it
  decided_at           TEXT NOT NULL       -- the row's updated_at while nothing changed it since
) STRICT;
