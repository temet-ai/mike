import { ApiError } from '$lib/api';

/** One judged verdict on an operator turn. Wire shape follows crates/mike-features/src/api/turn_verdicts/dto.rs. */
export interface TurnVerdict {
	id: number;
	created_at: string;
	mode: string;
	source: string;
	model: string;
	reaction: string | null;
	delivery: string | null;
	legacy_label: string | null;
	confidence: number;
	rationale: string;
	unmet_ask: string;
	is_live_projection?: boolean;
}

export interface TurnVerdictsPage {
	turn_id: number;
	live_verdict_id: number | null;
	verdicts: TurnVerdict[];
	total: number;
	limit: number;
	offset: number;
}

export function turnVerdictsPath(turnId: number): string {
	return `/api/operator-turns/${turnId}/verdicts`;
}

export async function getTurnVerdicts(turnId: number): Promise<TurnVerdictsPage> {
	const path = turnVerdictsPath(turnId);
	const res = await fetch(path, { headers: { accept: 'application/json' } });
	if (!res.ok) {
		throw new ApiError(`GET ${path} failed: ${res.status} ${res.statusText}`, res.status, path);
	}
	return (await res.json()) as TurnVerdictsPage;
}
