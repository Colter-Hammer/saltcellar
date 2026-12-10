-- Look-alike payees the normalizer found when it made a new payee (docs/spec/m3-categorization-review.md#1-normalize).
-- Shipped migrations are never edited (scripts/migrations.py): change the schema with a new one.
-- Stored for the merge prompt; nothing acts on a pair until the household merges it *(agent)*.

CREATE TABLE payee_look_alikes (
  payee_id       INTEGER NOT NULL REFERENCES payees(id) ON DELETE CASCADE, -- the payee made
  look_alike_id  INTEGER NOT NULL REFERENCES payees(id) ON DELETE CASCADE, -- the one it resembles
  PRIMARY KEY (payee_id, look_alike_id),
  CHECK (payee_id <> look_alike_id)
) STRICT;
