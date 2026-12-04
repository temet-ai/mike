import type { DoctorReport } from '$lib/api/launches';

type Check = DoctorReport['checks'][number];

export interface DoctorView {
	failed: Check[];
	passed: Check[];
}

const PAIR = /^(probe|validate): (.+)$/;

/** A command whose output line ends at its colon printed nothing; say so instead of leaving the colon. */
export function cleanDetail(detail: string): string {
	return /:\s*$/.test(detail) ? `${detail.replace(/:\s*$/, '')} and printed no output` : detail;
}

/**
 * The doctor runs the same three checks as a probe and again inside the validation. Each pair is one
 * row that passes only when both passed. A previous run's "last validation" is dropped when this run
 * failed, since a green line under a red verdict contradicts it.
 */
export function viewDoctor(report: DoctorReport): DoctorView {
	const rows: Check[] = [];
	const seen = new Map<string, number>();
	for (const check of report.checks) {
		const pair = PAIR.exec(check.name);
		if (!pair) {
			rows.push({ ...check, detail: cleanDetail(check.detail) });
			continue;
		}
		const name = pair[2]!;
		const index = seen.get(name);
		const detail = cleanDetail(check.detail);
		if (index === undefined) {
			seen.set(name, rows.length);
			rows.push({ ...check, name, detail });
			continue;
		}
		const first = rows[index]!;
		rows[index] = {
			...first,
			passed: first.passed && check.passed,
			detail: first.passed && !check.passed ? detail : first.detail,
			remedy: first.remedy ?? check.remedy
		};
	}
	const visible = rows.filter((row) => report.passed || row.name !== 'last validation');
	return {
		failed: visible.filter((row) => !row.passed),
		passed: visible.filter((row) => row.passed)
	};
}
