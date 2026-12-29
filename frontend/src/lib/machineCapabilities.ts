/** Plain names for a machine's capability keys; mirrors `Capability::noun` in crates/mike-base/src/machine_state/mod.rs. */
const NAMES: Record<string, string> = {
	'provider:openrouter': 'OpenRouter provider',
	'provider:claude': 'Claude provider',
	'provider:codex': 'Codex provider',
	'provider:local': 'local provider',
	'provider:agy': 'agy provider',
	'cli:claude': 'claude CLI',
	'account:claude': 'Claude account',
	'cli:codex': 'codex CLI',
	'cli:agy': 'agy CLI',
	'key:openrouter': 'OpenRouter key',
	'key:local_llm': 'local LLM key',
	'endpoint:local_llm': 'local LLM',
	'endpoint:embedder': 'embedder',
	'endpoint:reranker': 'reranker'
};

export function capabilityName(key: string): string {
	const known = NAMES[key];
	if (known) return known;
	if (key.startsWith('setting:')) return `setting ${key.slice('setting:'.length)}`;
	return key;
}
