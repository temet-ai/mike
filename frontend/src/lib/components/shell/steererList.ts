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
