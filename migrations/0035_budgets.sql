-- A spending target for one category or one group, judged over windows of `period_months`
-- (docs/spec/m4-budgets-reports.md#budgets).
CREATE TABLE budgets (
  id             INTEGER PRIMARY KEY,
  category_id    INTEGER REFERENCES categories(id),
  group_id       INTEGER REFERENCES category_groups(id),
  period_months  INTEGER NOT NULL DEFAULT 1 CHECK (period_months >= 1),
  anchor_month   TEXT NOT NULL,              -- 'YYYY-MM', first window's start
  repeats        INTEGER NOT NULL DEFAULT 1,
  archived_month TEXT,                       -- 'YYYY-MM' it was removed; NULL while active
  CHECK ((category_id IS NULL) <> (group_id IS NULL))
) STRICT;

-- Target history: a change applies from that window forward; earlier windows keep old targets.
CREATE TABLE budget_targets (
  budget_id      INTEGER NOT NULL REFERENCES budgets(id) ON DELETE CASCADE,
  effective_from TEXT NOT NULL,             -- window start 'YYYY-MM'
  target_minor   INTEGER NOT NULL CHECK (target_minor >= 0),
  PRIMARY KEY (budget_id, effective_from)
) STRICT;

-- One-off override for a single window ("December: Gifts $600").
CREATE TABLE budget_overrides (
  budget_id    INTEGER NOT NULL REFERENCES budgets(id) ON DELETE CASCADE,
  window_start TEXT NOT NULL,
  target_minor INTEGER NOT NULL CHECK (target_minor >= 0),
  PRIMARY KEY (budget_id, window_start)
) STRICT;
