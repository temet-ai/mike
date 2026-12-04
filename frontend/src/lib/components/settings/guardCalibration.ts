/** One line of the guard calibration block as three cells: question, scope, and what it says. */
export interface CalibrationLine {
	question: string;
	scope: string;
	value: string;
}

/** `2026-12-04T03:03:49Z` as `05:03 SAST, 4 Dec`. */
export function sast(iso: string): string {
	const date = new Date(iso);
	if (Number.isNaN(date.getTime())) return iso;
	const parts = new Intl.DateTimeFormat('en-GB', {
		timeZone: 'Africa/Johannesburg',
		day: 'numeric',
		month: 'short',
		hour: '2-digit',
		minute: '2-digit',
		hour12: false
	}).formatToParts(date);
	const get = (type: string): string => parts.find((p) => p.type === type)?.value ?? '';
	return `${get('hour')}:${get('minute')} SAST, ${get('day')} ${get('month')}`;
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
