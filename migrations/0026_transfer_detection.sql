-- Transfer detection (docs/spec/m3-categorization-review.md#2-transfer-detection).
-- Shipped migrations are never edited (scripts/migrations.py): change the schema with a new one.

-- A row the pipeline hasn't run on yet: new from sync or a file, or the leg left over from a pair
-- that came apart. The pipeline runs once a whole sync or file is in, so that every account's rows
-- are there to be paired; the mark outlives a crash in between *(agent)*.
ALTER TABLE transactions ADD COLUMN needs_pipeline INTEGER NOT NULL DEFAULT 0;

-- Both are looked up every 30 seconds, and nearly always empty *(agent)*.
CREATE INDEX idx_txn_needs_pipeline ON transactions(id) WHERE needs_pipeline = 1;
CREATE INDEX idx_txn_awaiting ON transactions(awaiting_transfer_until)
  WHERE awaiting_transfer_until IS NOT NULL;

-- The rows that could still be a transfer's leg: not a leg already, not split, and not
-- categorized by the household (by a person, or in Actual) or left to it ("Decide later").
-- A manual row always has the category typed with it, so it counts whatever its category *(agent)*.
CREATE VIEW v_possible_legs AS
SELECT t.id, t.account_id, t.date, t.amount_minor, t.raw_description,
       t.status = 'pending' AS pending, t.source = 'manual' AS manual,
       EXISTS (SELECT 1 FROM import_batch_rows ib JOIN import_batches b ON b.id = ib.batch_id
               WHERE ib.transaction_id = t.id AND b.undone_at IS NULL
                 AND ib.source_disposition = 'transfer') AS marked_transfer
FROM transactions t
WHERE (t.categorized_by IS NULL OR t.categorized_by IN ('history','rule') OR t.source = 'manual')
  AND NOT EXISTS (SELECT 1 FROM transaction_splits sp WHERE sp.transaction_id = t.id)
  AND NOT EXISTS (SELECT 1 FROM transfers tr WHERE tr.from_txn_id = t.id OR tr.to_txn_id = t.id)
  AND NOT EXISTS (SELECT 1 FROM import_batch_rows ib JOIN import_batches b ON b.id = ib.batch_id
                  WHERE ib.transaction_id = t.id AND b.undone_at IS NULL
                    AND ib.source_disposition = 'undecided');

-- As in 0006, but a row waiting for its transfer partner counts as Uncategorized meanwhile, and a
-- manual row that is a Transfer candidate, which keeps its category, doesn't count.
DROP VIEW v_category_lines;
CREATE VIEW v_category_lines AS
SELECT t.id AS txn_id, t.account_id, t.date, t.status, sp.category_id, sp.amount_minor
FROM transactions t
JOIN accounts a ON a.id = t.account_id AND a.role = 'budgeted'
JOIN transaction_splits sp ON sp.transaction_id = t.id
WHERE t.exclude_from_budget = 0
UNION ALL
SELECT t.id, t.account_id, t.date, t.status, t.category_id, t.amount_minor
FROM transactions t
JOIN accounts a ON a.id = t.account_id AND a.role = 'budgeted'
WHERE t.exclude_from_budget = 0
  AND NOT EXISTS (SELECT 1 FROM transaction_splits sp WHERE sp.transaction_id = t.id)
  AND NOT EXISTS (SELECT 1 FROM transfers tr WHERE tr.from_txn_id = t.id OR tr.to_txn_id = t.id);

-- Rows synced or read from a file before there was transfer detection, and still uncategorized,
-- go through the pipeline once more at the next start, an Actual import's leftovers included; those
-- it hasn't been over yet (they have no reason) have their own pass.
UPDATE transactions SET needs_pipeline = 1
WHERE category_id IS NULL AND categorized_by IS NULL AND source <> 'manual'
  AND id IN (SELECT id FROM v_possible_legs)
  AND NOT (categorization_reason IS NULL AND id IN
                (SELECT ib.transaction_id FROM import_batch_rows ib
                 JOIN import_batches b ON b.id = ib.batch_id
                 WHERE b.format = 'actual' AND b.undone_at IS NULL));
