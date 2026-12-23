-- Every category change after a row first lands (docs/spec/schema.sql): feeds payee history, rule
-- suggestions and the accuracy page (docs/spec/m3-categorization-review.md).
-- Shipped migrations are never edited (scripts/migrations.py): change the schema with a new one.

CREATE TABLE categorization_feedback (
  id                    INTEGER PRIMARY KEY,
  transaction_id        INTEGER NOT NULL REFERENCES transactions(id) ON DELETE CASCADE,
  previous_category_id  INTEGER REFERENCES categories(id),
  previous_by           TEXT,               -- categorized_by before the change
  final_category_id     INTEGER REFERENCES categories(id),
  top_suggestion_id     INTEGER REFERENCES categories(id), -- Review only: the first suggestion shown
  user_id               INTEGER REFERENCES users(id),
  created_at            TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
) STRICT;
CREATE INDEX idx_feedback_txn ON categorization_feedback(transaction_id);
