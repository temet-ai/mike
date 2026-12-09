import type { SteerQuestionStatus } from '$lib/api/steerQuestions';

/** A promotion gate in words: what shows on the row, and the full reading for its tooltip. */
export interface GateReading {
	passes: boolean;
	text: string;
	tip: string;
}

type Gate = SteerQuestionStatus['gate'][string] | undefined;

const LABELLED = /^labelled (\d+) < (\d+)$/;
const PRECISION = /^precision (None|[\d.]+) < ([\d.]+)$/;
const WILSON = /^wilson low (None|[\d.]+) < ([\d.]+)$/;
const PRECONDITION = /^precondition (\S+) not met$/;

function pct(value: string | number): string {
	return `${Math.round(Number(value) * 100)}%`;
}

/**
 * The gate's reasons arrive as `labelled 0 < 40`, `precision None < 0.85` and
 * `precondition x not met`. A value that is `None` is not measured yet; the row says only what is
 * short or measured, and the tooltip names every clause and the precondition id.
 */
export function readGate(gate: Gate): GateReading {
	if (gate?.passes) return { passes: true, text: 'gate passes', tip: 'Every gate clause is met.' };
	const shown: string[] = [];
	const tip: string[] = [];
	for (const reason of gate?.reasons ?? []) {
		const labelled = LABELLED.exec(reason);
		const precision = PRECISION.exec(reason);
		const wilson = WILSON.exec(reason);
		const precondition = PRECONDITION.exec(reason);
		if (labelled) {
			shown.push(`needs ${labelled[2]} labels, has ${labelled[1]}`);
			tip.push(`${labelled[1]} of ${labelled[2]} labels needed`);
		} else if (precision || wilson) {
			const m = (precision ?? wilson)!;
			const name = precision ? 'precision' : '95% interval low';
			const needs = `needs ${pct(m[2]!)}`;
			if (m[1] === 'None') tip.push(`${name} not measured yet, ${needs}`);
			else {
				shown.push(`${name} ${pct(m[1]!)}, ${needs}`);
				tip.push(`${name} ${pct(m[1]!)}, ${needs}`);
			}
		} else if (precondition) {
			shown.push('a precondition is not met');
			tip.push(`precondition ${precondition[1]} is not met`);
		} else {
			shown.push(reason);
			tip.push(reason);
		}
	}
	return {
		passes: false,
		text: shown.join('; ') || 'gate not met',
		tip: tip.join('; ') || 'The gate is not met.'
	};
}

/** The effect check in words. `readable` means enough held-back sessions have been seen. */
export function effectText(status: string): string {
	if (status === 'monitoring') return 'effect too early to read';
	if (status === 'readable') return 'effect readable';
	return `effect ${status.replaceAll('_', ' ')}`;
}
