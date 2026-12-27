-- Rules the app proposes (docs/spec/m3-categorization-review.md#rule-suggestions); never applied
-- until a person accepts one.
-- Shipped migrations are never edited (scripts/migrations.py): change the schema with a new one.

CREATE TABLE rule_suggestions (
  id          INTEGER PRIMARY KEY,
  trigger     TEXT NOT NULL CHECK (trigger IN ('repeated_correction','amount_pattern','consistent_review_pick',
                                               'recheck_keep','actual_import','one_legged_transfer')),
                                            -- one_legged_transfer: a description names a balances-only
                                            -- account (last-4 or institution) → mark_transfer_to
  payee_id    INTEGER REFERENCES payees(id) ON DELETE CASCADE,
  conditions  TEXT NOT NULL,                -- same JSON shape as rules
  actions     TEXT NOT NULL,
  status      TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','accepted','dismissed')),
  rule_id     INTEGER REFERENCES rules(id) ON DELETE SET NULL, -- set when accepted
  created_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
) STRICT;
