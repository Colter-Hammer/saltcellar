-- Pairs the household said aren't transfers (docs/spec/m3-categorization-review.md#transfers-screen).
-- Shipped migrations are never edited (scripts/migrations.py): change the schema with a new one.

-- Detection never pairs these two rows again, nor counts them as each other's rivals, so either
-- can still pair with its real other side *(agent)*.
CREATE TABLE rejected_transfers (
  from_txn_id INTEGER NOT NULL REFERENCES transactions(id) ON DELETE CASCADE,
  to_txn_id   INTEGER NOT NULL REFERENCES transactions(id) ON DELETE CASCADE,
  PRIMARY KEY (from_txn_id, to_txn_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX idx_rejected_transfers_to ON rejected_transfers(to_txn_id);
