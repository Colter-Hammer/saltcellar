-- The names merged payees had, and which payees an import made
-- (docs/spec/m3-categorization-review.md#rules--payees).
-- Shipped migrations are never edited (scripts/migrations.py): change the schema with a new one.

-- A name typed by hand, or in an Actual import, follows these; bank text follows payee_aliases.
-- A table of its own because one spelling can be one payee's bank alias and another's merged
-- name *(agent)*.
CREATE TABLE payee_merged_names (
  normalized_text TEXT PRIMARY KEY,
  payee_id        INTEGER NOT NULL REFERENCES payees(id) ON DELETE CASCADE
) STRICT;

-- Set while a payee is only what an import made of it: undoing the import may delete it. A change
-- by the household clears it. Payees from before this migration have none, so undo keeps them
-- *(agent)*.
ALTER TABLE payees ADD COLUMN created_by_batch_id INTEGER;
