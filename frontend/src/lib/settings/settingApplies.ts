import type { SettingMeta } from '$lib/api/settings';

export interface SettingApplies {
	label: string;
	detail: string;
}

/** When a change to a setting takes effect. `next_cycle` is the usual case and is never marked on a row. */
export const SETTING_APPLIES: Record<string, SettingApplies> = {
	on_restart: { label: 'On restart', detail: 'A change applies when mike restarts.' },
	next_cycle: {
		label: 'Next cycle',
		detail: "A change applies on the worker's next cycle, with no restart."
	},
	next_message: {
		label: 'Next message',
		detail: 'A change applies to the next message you send, with no restart.'
	},
	next_conversation: {
		label: 'Next conversation',
		detail:
			'A change applies to the next conversation you start. One already open keeps what it started with.'
	}
};

export const DEFAULT_APPLIES = 'next_cycle';

export interface GroupMark {
	/** The tag the section header carries for the rows that share it; `null` when no row group does. */
	badge: string | null;
	/** What the rows share: a row marks itself only when its own value differs from this. */
	baseApplies: string;
	/** Every row is a per-session setting, so the header says so once. */
	hideScope: boolean;
}

/**
 * What a group of rows shares, so the section header says it once and only the rows that differ
 * mark themselves: every row per session, or three or more rows (more than half) with the same
 * unusual timing.
 */
export function groupMark(rows: SettingMeta[]): GroupMark {
	const none: GroupMark = { badge: null, baseApplies: DEFAULT_APPLIES, hideScope: false };
	if (rows.length === 0) return none;
	if (rows.every((r) => r.scope === 'session')) {
		return { badge: 'Per session', baseApplies: DEFAULT_APPLIES, hideScope: true };
	}
	const counts = new Map<string, number>();
	for (const r of rows) counts.set(r.applies, (counts.get(r.applies) ?? 0) + 1);
	for (const [applies, n] of counts) {
		const known = SETTING_APPLIES[applies];
		if (applies !== DEFAULT_APPLIES && known && n >= 3 && n * 2 > rows.length) {
			return { badge: known.label, baseApplies: applies, hideScope: false };
		}
	}
	return none;
}
