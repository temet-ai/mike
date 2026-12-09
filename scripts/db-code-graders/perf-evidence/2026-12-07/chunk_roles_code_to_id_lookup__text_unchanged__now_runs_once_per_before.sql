SELECT code, id FROM memory.chunk_roles WHERE code = ANY(ARRAY['prompt','assistant']::text[]);
