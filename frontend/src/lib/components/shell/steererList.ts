/** One steerer of a session as the Session controls list shows it. */
export interface SteererListRow {
	key: string;
	name: string;
	mode: string | null;
	authority: string | null;
	/** Set while the session is enrolled; the row's Disenrol button needs it. */
	enrolmentId: number | null;
	tally: string;
}

/**
 * The one wording of how often a steerer acted: "0 fired" until it has evaluated something, then
 * "12 evaluated · 3 fired", with "· 2 delivered" only when something was delivered.
 */
export function steererTally(evaluated: number, fired: number, delivered?: number): string {
	const parts: string[] = [];
	if (evaluated > 0) parts.push(`${evaluated} evaluated`);
	parts.push(`${fired} fired`);
	if (fired > 0 && delivered !== undefined) parts.push(`${delivered} delivered`);
	return parts.join(' · ');
}

/**
 * What every row of the list shares, said once on the list's label row ("Drive · Command · none
 * fired"), and what a row still has to say itself: only the values that differ from its siblings.
 * One row has nothing to share, so it keeps its own.
 */
export function commonSteererFacts(
	rows: SteererListRow[],
	labelMode: (mode: string) => string,
	labelAuthority: (authority: string) => string
): {
	text: string;
	own: (row: SteererListRow) => { tags: string; tally: string };
} {
	const shared = (get: (r: SteererListRow) => string | null): string | null => {
		if (rows.length < 2) return null;
		const vals = rows.map(get).filter((v): v is string => v !== null);
		return vals.length > 0 && vals.every((v) => v === vals[0]) ? vals[0]! : null;
	};
	const mode = shared((r) => r.mode);
	const authority = shared((r) => r.authority);
	const tally = shared((r) => r.tally);
	return {
		text: [
			mode === null ? null : labelMode(mode),
			authority === null ? null : labelAuthority(authority),
			tally === null ? null : tally === '0 fired' ? 'none fired' : tally
		]
			.filter((p) => p !== null)
			.join(' · '),
		own: (row) => ({
			tags: [
				mode === null && row.mode !== null ? labelMode(row.mode) : null,
				authority === null && row.authority !== null ? labelAuthority(row.authority) : null
			]
				.filter((p) => p !== null)
				.join(' · '),
			tally: tally === null ? row.tally : ''
		})
	};
}
