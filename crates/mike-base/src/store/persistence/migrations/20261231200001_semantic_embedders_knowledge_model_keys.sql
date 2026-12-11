-- The model of record (memory.semantic_embedders, status 'current') is now the record for every
-- vector table, not only semantic items. Knowledge chunks are keyed by a hash of model, chunk size
-- and prefix version (embed_worker/knowledge_key.rs), which SQL cannot derive, so the record keeps
-- the knowledge keys it stands for. The record check fills them on its first pass (#704).
ALTER TABLE memory.semantic_embedders
    ADD COLUMN IF NOT EXISTS knowledge_model_keys text[] NOT NULL DEFAULT '{}';
