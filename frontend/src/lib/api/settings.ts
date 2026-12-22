import { ApiError } from '$lib/api';
import { machineLabel } from '$lib/format';
import { cachedGet, invalidateApiCache } from '$lib/stores/cache/apiCache.svelte';

export interface SettingMeta {
	key: string;
	group: string;
	kind: 'bool' | 'int' | 'float' | 'string' | 'text' | 'string_list' | 'enum' | 'json';
	scope: 'session' | 'global';
	/**
	 * `next_conversation` covers the prompt assistant's `read_*` sources (G10): the service
	 * snapshots them into a conversation at creation, so a change to `read_*` while a
	 * conversation is open doesn't affect it — only a NEW conversation sees it, unlike
	 * `next_message` (model, effort, instructions), which the service re-reads every message.
	 */
	applies: 'new_sessions' | 'on_restart' | 'next_cycle' | 'next_message' | 'next_conversation';
	default: SettingValue;
	label: string;
	description: string;
	value: SettingValue;
	min_i64?: number;
	max_i64?: number;
	min_f64?: number;
	max_f64?: number;
	max_len?: number;
	enum_variants?: string[];
	/**
	 * Only on the answer to a save of a model setting: the machines that cannot run the saved
	 * value, each with the reason. The value is stored and used everywhere else.
	 */
	not_run_on?: NotRunOn[];
}

/** One machine a saved model setting will not be used on, and why. */
export interface NotRunOn {
	machine_uuid: string;
	name: string;
	reason: string;
}

/** "mac, infra": the machines a saved value will not be used on, by name. */
export function notRunOnNames(rows: NotRunOn[] | undefined): string {
	return (rows ?? []).map((row) => machineLabel(row.name, row.machine_uuid)).join(', ');
}

/** "mac has not reported what it can run; infra: the agy CLI: not logged in", one clause per machine. */
export function notRunOnReasons(rows: NotRunOn[] | undefined): string {
	return (rows ?? [])
		.map((row) => `${machineLabel(row.name, row.machine_uuid)}: ${row.reason}`)
		.join('; ');
}

/**
 * "Not used on mac: has not reported what it can run", or null when every machine runs it.
 * `lead` replaces "Not used on", e.g. "Fast: not used on".
 */
export function notRunOnText(rows: NotRunOn[] | undefined, lead = 'Not used on'): string | null {
	if (!rows || rows.length === 0) return null;
	return `${lead} ${notRunOnReasons(rows)}`;
}

/**
 * `null` is an optional number left empty (the server then uses its own default); a
 * number map is the value of a `json` setting.
 */
export type SettingValue = boolean | number | string | string[] | null | Record<string, number>;

export interface SettingsCatalogueResponse {
	settings: SettingMeta[];
	steerer_openrouter_configured_via_env: boolean;
}

export interface FeatureDto {
	key: string;
	enabled: boolean;
	scope: 'session' | 'global';
	applies: string;
	/** Only on a toggle that a part of mike declares; the others have theirs in featureCopy.ts. */
	label?: string;
	description?: string;
}

export interface FeaturesResponse {
	features: FeatureDto[];
}

export interface AppliesNote {
	label: string;
	detail: string;
}

export function toggleAppliesNote(applies: string): AppliesNote {
	switch (applies) {
		case 'new_sessions':
			return {
				label: 'New sessions',
				detail:
					'Applies to sessions that start after the change. Open sessions keep the setting they started with.'
			};
		case 'next_cycle':
			return {
				label: 'Next cycle',
				detail: 'Applies on the next worker cycle, with no restart.'
			};
		case 'immediate':
			return { label: 'At once', detail: 'Applies at once, on or off, with no restart.' };
		case 'live_disable':
			return {
				label: 'Restart to turn on',
				detail:
					'Turning it off takes about a minute, with no restart. Turning it back on needs a restart.'
			};
		case 'on_restart':
		default:
			return { label: 'On restart', detail: 'Applies on the next restart.' };
	}
}

export function describeToggleApplies(applies: string): string {
	return toggleAppliesNote(applies).detail;
}

export async function getFeatures(): Promise<FeatureDto[]> {
	const path = '/api/settings/features';
	return cachedGet(path, async () => {
		const res = await fetch(path, { headers: { accept: 'application/json' } });
		if (!res.ok) {
			throw new ApiError(`GET ${path} failed: ${res.status} ${res.statusText}`, res.status, path);
		}
		const data = (await res.json()) as FeaturesResponse | FeatureDto[];
		return Array.isArray(data) ? data : (data.features ?? []);
	});
}

export async function patchFeature(key: string, enabled: boolean): Promise<FeatureDto> {
	const path = `/api/settings/features/${encodeURIComponent(key)}`;
	const res = await fetch(path, {
		method: 'PATCH',
		headers: {
			'content-type': 'application/json',
			accept: 'application/json'
		},
		body: JSON.stringify({ enabled })
	});
	if (!res.ok) {
		let message = `PATCH ${path} failed: ${res.status} ${res.statusText}`;
		try {
			const errBody = (await res.json()) as { error?: string };
			if (errBody && typeof errBody.error === 'string' && errBody.error.length > 0) {
				message = errBody.error;
			}
		} catch {
			// The error response has no JSON body; keep the message built from the status.
		}
		throw new ApiError(message, res.status, path);
	}
	void invalidateApiCache('/api/settings');
	return (await res.json()) as FeatureDto;
}

export type SyncTableCount = [table: string, inserted: number];

export interface SyncReportDto {
	tables: SyncTableCount[];
	total_rows: number;
}

export interface SyncStatusDto {
	last_run_at: string | null;
	dest_reachable: boolean;
	last_report: SyncReportDto;
	last_error: string | null;
}

export async function getSyncStatus(): Promise<SyncStatusDto> {
	const path = '/api/sync/status';
	return cachedGet(path, async () => {
		const res = await fetch(path, { headers: { accept: 'application/json' } });
		if (!res.ok) {
			throw new ApiError(`GET ${path} failed: ${res.status} ${res.statusText}`, res.status, path);
		}
		return (await res.json()) as SyncStatusDto;
	});
}

export async function getSettings(): Promise<SettingsCatalogueResponse> {
	const path = '/api/settings';
	return cachedGet(path, async () => {
		const res = await fetch(path, { headers: { accept: 'application/json' } });
		if (!res.ok) {
			throw new ApiError(`GET ${path} failed: ${res.status} ${res.statusText}`, res.status, path);
		}
		return (await res.json()) as SettingsCatalogueResponse;
	});
}

export async function patchSetting(
	key: string,
	value: SettingValue,
	changeReason?: string
): Promise<SettingMeta> {
	const path = `/api/settings/${encodeURIComponent(key)}`;
	const res = await fetch(path, {
		method: 'PATCH',
		headers: {
			'content-type': 'application/json',
			accept: 'application/json',
			...(changeReason ? { 'X-Change-Reason': encodeURIComponent(changeReason.trim()) } : {})
		},
		body: JSON.stringify({ value })
	});
	if (!res.ok) {
		let message = `PATCH ${path} failed: ${res.status} ${res.statusText}`;
		if (res.status === 503) {
			message =
				'Persistence is disabled — settings cannot be saved until the capture stack restarts with a database.';
		}
		try {
			const errBody = (await res.json()) as { error?: string };
			if (errBody && typeof errBody.error === 'string' && errBody.error.length > 0) {
				message = errBody.error;
			}
		} catch {
			// The error response has no JSON body; keep the message built from the status.
		}
		throw new ApiError(message, res.status, path);
	}
	void invalidateApiCache('/api/settings');
	return (await res.json()) as SettingMeta;
}
