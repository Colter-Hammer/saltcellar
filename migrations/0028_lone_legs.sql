-- Lone legs (docs/spec/m3-categorization-review.md#transfers-screen): one side of a transfer with no
-- other side here, listed on the Transfers screen for the household to decide.
-- Shipped migrations are never edited (scripts/migrations.py): change the schema with a new one.

-- Rows with no category that wait for their transfer partner, or that an Actual import marked
-- Transfer. The marked ones are Transfer candidates, so like the others they neither wait in Review
-- nor count as spending until decided; one still waiting for its partner counts as Uncategorized.
CREATE VIEW v_lone_legs AS
SELECT l.id, l.marked_transfer
FROM v_possible_legs l JOIN transactions t ON t.id = l.id
WHERE t.category_id IS NULL AND (t.awaiting_transfer_until IS NOT NULL OR l.marked_transfer);

-- As in 0024, but without the rows Actual marked Transfer.
DROP VIEW v_review_inbox;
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
                    AND ib.source_disposition IN ('undecided','transfer'));

-- As in 0026, but without the rows Actual marked Transfer that are still undecided.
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
  AND NOT EXISTS (SELECT 1 FROM transfers tr WHERE tr.from_txn_id = t.id OR tr.to_txn_id = t.id)
  AND NOT EXISTS (SELECT 1 FROM v_lone_legs l WHERE l.id = t.id AND l.marked_transfer);
