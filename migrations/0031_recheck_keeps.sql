-- History re-check (docs/spec/m3-categorization-review.md#history-re-check): a row the user chose to
-- Keep is never flagged again.
-- Shipped migrations are never edited (scripts/migrations.py): change the schema with a new one.

CREATE TABLE recheck_keeps (
  transaction_id INTEGER PRIMARY KEY REFERENCES transactions(id) ON DELETE CASCADE,
  kept_by        INTEGER REFERENCES users(id),
  kept_at        TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
) STRICT;
