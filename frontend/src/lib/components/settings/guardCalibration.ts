/** One line of the guard calibration block as three cells: question, scope, and what it says. */
export interface CalibrationLine {
	question: string;
	scope: string;
	value: string;
}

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

/** The scope and value every line shares, or `null` when the lines differ and each row must say its own. */
export function sharedByLines(lines: CalibrationLine[]): { scope: string; value: string } | null {
	const first = lines[0];
	if (!first) return null;
	return lines.every((l) => l.scope === first.scope && l.value === first.value)
		? { scope: first.scope, value: first.value }
		: null;
}

const TOO_FEW = /^too few labelled candidates \((\d+), need (\d+)\)\.?$/;

function valueOf(text: string): string {
	const few = TOO_FEW.exec(text);
	return few ? `${few[1]} of ${few[2]} labelled` : text.replace(/\.$/, '');
}

/**
 * The block's lines come as `- relapse, all projects: too few labelled candidates (0, need 20).`
 */
export function calibrationLines(block: { text: string }): CalibrationLine[] {
	const parsed: CalibrationLine[] = [];
	for (const raw of block.text.split('\n')) {
		const match = /^- (\w+), ([^:]+): (.*)$/.exec(raw);
		if (match) parsed.push({ question: match[1]!, scope: match[2]!, value: valueOf(match[3]!) });
	}
	return parsed;
}
