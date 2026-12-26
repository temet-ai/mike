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
	/** Null, as is `unmet_ask`, when `input_is_left_out`. */
	rationale: string | null;
	unmet_ask: string | null;
	/** The turn or its reply is left out of what mike learns from: the judge's words are withheld. */
	input_is_left_out?: boolean;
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

/** One session-judge verdict. Wire shape follows crates/mike-features/src/store/persistence/session_end/reads.rs. */
export interface SessionVerdict {
	id: number;
	outcome: string;
	quality_score: number | null;
	rationale: string | null;
	judge_model: string;
	rubric_version: number;
	judged_at: string;
	mode: string;
	bundle_id: number | null;
	end_label: string | null;
	failure_tags: string[];
}

export interface SessionVerdictsPage {
	session_id: string;
	total: number;
	verdicts: SessionVerdict[];
}

export async function getSessionVerdicts(sessionId: string): Promise<SessionVerdictsPage> {
	const path = `/api/sessions/${encodeURIComponent(sessionId)}/verdicts`;
	const res = await fetch(path, { headers: { accept: 'application/json' } });
	if (!res.ok) {
		throw new ApiError(`GET ${path} failed: ${res.status} ${res.statusText}`, res.status, path);
	}
	return (await res.json()) as SessionVerdictsPage;
}
