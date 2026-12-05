-- A lesson the proxy injected is held only while the session's thread root holds the block
-- that carried it (temet-ai/mike#617). block_source and block_sha256 name that block, keyed
-- as requests.injected_blocks keys it: the source attribute and the SHA-256 of the trimmed
-- inner text. Once a compaction starts a root without that block, the lesson may go again.
-- NULL for lessons a client gave (route 'mod', which forgets its rows when the client
-- refreshes) or that a request carried as a tag (route 'body'): those count as held until
-- the revision changes or the client refreshes.
--
-- Two nullable columns with no default: a catalogue-only change, no table rewrite.

SET LOCAL lock_timeout = '5s';

ALTER TABLE memory.lesson_holdings
    ADD COLUMN IF NOT EXISTS block_source text,
    ADD COLUMN IF NOT EXISTS block_sha256 text;

COMMENT ON COLUMN memory.lesson_holdings.block_source IS 'Source attribute of the <system-reminder> block that carried the lesson, when the proxy injected it; with block_sha256 it names the block the session''s thread root must still hold.';
COMMENT ON COLUMN memory.lesson_holdings.block_sha256 IS 'SHA-256 of the trimmed inner text of the block that carried the lesson, as requests.injected_blocks.content_sha256 records it.';
