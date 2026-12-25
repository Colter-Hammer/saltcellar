-- Rules (docs/spec/m3-categorization-review.md#4-rules): user-approved, tried in the pipeline before
-- the payee history vote.
-- Shipped migrations are never edited (scripts/migrations.py): change the schema with a new one.

CREATE TABLE rules (
  id         INTEGER PRIMARY KEY,
  name       TEXT NOT NULL,
  priority   INTEGER NOT NULL DEFAULT 100,  -- tie-break only; run order = specificity
  enabled    INTEGER NOT NULL DEFAULT 1,
  conditions TEXT NOT NULL,                 -- JSON array, ALL must match. Each: {"field": ..., "op": ..., "value": ...}
                                            --   payee_id: is | raw_description: contains, matches (regex, case-insensitive)
                                            --   amount_minor: is, between ([a, b]), sign ("in"/"out") | account_id: is
                                            --   bank_category: is, contains (case-insensitive)
  actions    TEXT NOT NULL,                 -- JSON array. Each one of: {"set_category": id}, {"rename_payee": id},
                                            --   {"send_to_review": true}, {"add_tag": id}, {"mark_transfer_to": account_id}
                                            -- No split actions in v1.
  created_by INTEGER REFERENCES users(id),
  created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
) STRICT;

-- The payees, accounts, categories and tags rules name, disabled rules included. Foreign keys can't
-- reach into the JSON, so whatever deletes one of those looks here first *(agent)*.
CREATE VIEW v_rule_refs AS
SELECT r.id AS rule_id,
       CASE c.value ->> '$.field' WHEN 'payee_id' THEN 'payee' ELSE 'account' END AS kind,
       c.value ->> '$.value' AS ref_id
FROM rules r, json_each(r.conditions) c
WHERE c.value ->> '$.field' IN ('payee_id', 'account_id')
UNION ALL
SELECT r.id,
       CASE a.key WHEN 'set_category' THEN 'category' WHEN 'rename_payee' THEN 'payee'
                  WHEN 'add_tag' THEN 'tag' ELSE 'account' END,
       a.value
FROM rules r, json_each(r.actions) one, json_each(one.value) a
WHERE a.key <> 'send_to_review';
