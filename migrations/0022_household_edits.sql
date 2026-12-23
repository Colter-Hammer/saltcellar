-- Which of a transaction's payee, memo and tags a person has set by hand, so that undoing an import
-- leaves them, a duplicate merge keeps them and a re-import doesn't fill a cleared memo again or put
-- a removed tag back (docs/spec/schema.sql).
ALTER TABLE transactions ADD COLUMN payee_edited INTEGER NOT NULL DEFAULT 0;
ALTER TABLE transactions ADD COLUMN memo_edited INTEGER NOT NULL DEFAULT 0;
ALTER TABLE transactions ADD COLUMN tags_edited INTEGER NOT NULL DEFAULT 0;
