-- The Review inbox (docs/spec/m3-categorization-review.md#review).
-- Shipped migrations are never edited (scripts/migrations.py): change the schema with a new one.

-- Uncategorized, unsplit rows on budgeted accounts that aren't transfer legs (confirmed or
-- candidate), aren't waiting for a transfer partner, aren't review_quiet, and aren't Actual
-- "Decide later" rows. Ordered oldest first by the API.
CREATE VIEW v_review_inbox AS
SELECT t.*
FROM transactions t
JOIN accounts a ON a.id = t.account_id AND a.role = 'budgeted'
WHERE t.category_id IS NULL
  AND t.exclude_from_budget = 0
  AND t.review_quiet = 0
  AND t.awaiting_transfer_until IS NULL
  AND NOT EXISTS (SELECT 1 FROM transaction_splits sp WHERE sp.transaction_id = t.id)
  AND NOT EXISTS (SELECT 1 FROM transfers tr WHERE tr.from_txn_id = t.id OR tr.to_txn_id = t.id)
  AND NOT EXISTS (SELECT 1 FROM import_batch_rows ib JOIN import_batches b ON b.id = ib.batch_id
                  WHERE ib.transaction_id = t.id AND b.undone_at IS NULL
                    AND ib.source_disposition = 'undecided');

-- The view looks a row's split lines and imports up by the row, and the badge asks on every
-- screen: without these it reads both tables through for each waiting row *(agent)*.
CREATE INDEX idx_splits_txn ON transaction_splits(transaction_id);
CREATE INDEX idx_import_rows_txn ON import_batch_rows(transaction_id);
