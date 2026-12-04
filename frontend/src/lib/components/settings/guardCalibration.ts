/** What each guard question asks, in words; the code ids are the API's. */
const QUESTION_NAMES: Record<string, string> = {
	relapse: 'Repeats a behaviour already corrected',
	unbacked_wait: 'Waits on something nothing will report back',
	authorised_handback: 'Hands back a step already authorised',
	unobserved_done: 'Says it is done without checking'
};

export function questionName(code: string | null): string {
	if (code === null) return 'All questions';
	return QUESTION_NAMES[code] ?? code.replaceAll('_', ' ');
}

const TOO_FEW = /^too few labelled candidates \((\d+), need (\d+)\)$/;

/** One line of the guard calibration block: `- relapse, all projects: <result>; <base rates>.` */
export interface CalibrationLine {
	question: string;
	scope: string;
	/** Labels so far and the number needed, when the question has too few labelled candidates. */
	tooFew: { have: number; need: number } | null;
	/** What the line says besides the base rates, as the API wrote it. */
	result: string;
	/** The base rates (`the operator corrected 159 of 406 replied turns ...`), shared by every line. */
	rates: string[];
}

/**
 * The block's lines come as `- relapse, all projects: too few labelled candidates (0, need 20);
 * the operator corrected 159 of 406 replied turns in all projects; 17 of 128 ...closed in frustration.`
 */
export function calibrationLines(block: { text: string }): CalibrationLine[] {
	const parsed: CalibrationLine[] = [];
	for (const raw of block.text.split('\n')) {
		const match = /^- (\w+), ([^:]+): (.*)$/.exec(raw);
		if (!match) continue;
		const [result = '', ...rates] = match[3]!.replace(/\.$/, '').split('; ');
		const few = TOO_FEW.exec(result);
		parsed.push({
			question: match[1]!,
			scope: match[2]!,
			tooFew: few ? { have: Number(few[1]), need: Number(few[2]) } : null,
			result,
			rates
		});
	}
	return parsed;
}

/** The base rates when every line says the same, written once; otherwise `null`. */
export function sharedRates(lines: CalibrationLine[]): string | null {
	const first = lines[0];
	if (!first || first.rates.length === 0) return null;
	const text = first.rates.join(' · ');
	return lines.every((l) => l.rates.join(' · ') === text) ? ratesSentence(first.rates) : null;
}

const CORRECTED = /^the operator corrected (\d+) of (\d+) replied turns in (.+)$/;
const FRUSTRATED = /^(\d+) of (\d+) session ends in (.+?) closed in frustration$/;

/**
 * "You corrected 159 of 406 replied turns · 17 of 128 sessions ended in frustration, all projects": the
 * scope is said once when both rates share it. Text that does not match is kept as the API wrote it.
 */
export function ratesSentence(rates: string[]): string {
	const parts: string[] = [];
	const scopes = new Set<string>();
	for (const rate of rates) {
		const corrected = CORRECTED.exec(rate);
		const frustrated = FRUSTRATED.exec(rate);
		if (corrected) {
			parts.push(`You corrected ${corrected[1]} of ${corrected[2]} replied turns`);
			scopes.add(corrected[3]!);
		} else if (frustrated) {
			parts.push(`${frustrated[1]} of ${frustrated[2]} sessions ended in frustration`);
			scopes.add(frustrated[3]!);
		} else {
			return rates.join(' · ');
		}
	}
	const scope = scopes.size === 1 ? [...scopes][0]! : null;
	return scope === null ? rates.join(' · ') : `${parts.join(' · ')}, ${scope}`;
}

export const QUESTION_ORDER = [
	'relapse',
	'unbacked_wait',
	'authorised_handback',
	'unobserved_done'
];

/** "confirmed 4 of 8 (95% CI 0.22-0.78)", or `no labels yet` when nothing was labelled. */
export function confirmedText(row: {
	k: number;
	n: number;
	ci_low: number | null;
	ci_high: number | null;
}): string {
	if (row.n === 0) return 'no labels yet';
	const ci =
		row.ci_low !== null && row.ci_high !== null
			? ` (95% CI ${row.ci_low.toFixed(2)}-${row.ci_high.toFixed(2)})`
			: '';
	return `confirmed ${row.k} of ${row.n}${ci}`;
}
