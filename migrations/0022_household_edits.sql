-- Which of a transaction's memo and tags a person has set by hand, so a re-import doesn't fill a
-- cleared memo again or put a removed tag back (docs/spec/schema.sql).
ALTER TABLE transactions ADD COLUMN memo_edited INTEGER NOT NULL DEFAULT 0;
ALTER TABLE transactions ADD COLUMN tags_edited INTEGER NOT NULL DEFAULT 0;
