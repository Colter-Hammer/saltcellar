-- Where Review's first suggestion came from (docs/spec/m3-categorization-review.md#review): the
-- payee's history or the classifier, whose guesses for a payee with no history aren't something a
-- pick can correct. Shipped migrations are never edited (scripts/migrations.py): change the schema
-- with a new one.

ALTER TABLE categorization_feedback ADD COLUMN top_suggestion_by TEXT
  CHECK (top_suggestion_by IN ('history','classifier'));

-- Until now only history suggested anything.
UPDATE categorization_feedback SET top_suggestion_by = 'history' WHERE top_suggestion_id IS NOT NULL;
