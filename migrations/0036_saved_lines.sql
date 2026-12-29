-- Cash flow "Saved": net money moved from budgeted into tracking accounts (negative = withdrawn)
-- (docs/spec/m4-budgets-reports.md#cash-flow-definitions).
CREATE VIEW v_saved_lines AS
SELECT tr.id AS transfer_id,
       COALESCE(f.date, t2.date) AS date,
       CASE WHEN fa.role = 'budgeted' AND ta.role = 'tracking' THEN  ABS(COALESCE(f.amount_minor, t2.amount_minor))
            WHEN fa.role = 'tracking' AND ta.role = 'budgeted' THEN -ABS(COALESCE(f.amount_minor, t2.amount_minor))
       END AS saved_minor
FROM transfers tr
JOIN accounts fa ON fa.id = tr.from_account_id
JOIN accounts ta ON ta.id = tr.to_account_id
LEFT JOIN transactions f  ON f.id  = tr.from_txn_id
LEFT JOIN transactions t2 ON t2.id = tr.to_txn_id
WHERE fa.role <> ta.role
  AND tr.state = 'confirmed';
