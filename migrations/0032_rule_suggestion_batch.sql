-- The import an Actual rule's suggestion came with, so undoing that import takes it back
-- (docs/spec/m3-categorization-review.md#rule-suggestions).
-- Shipped migrations are never edited (scripts/migrations.py): change the schema with a new one.

ALTER TABLE rule_suggestions ADD COLUMN batch_id INTEGER REFERENCES import_batches(id) ON DELETE CASCADE;
