import type { LabelSource, PointDetail, TrainingSource } from '$lib/api/decisions';
import { answerWord } from './words';

/** The examples question by question and writer by writer, so that each is named once. */
export function trainingGroups(
	training: readonly TrainingSource[]
): { key: string; variant: string; axis: string; rows: TrainingSource[] }[] {
	const groups = new Map<string, TrainingSource[]>();
	for (const row of training) {
		const key = `${row.variant}/${row.axis}`;
		const rows = groups.get(key);
		if (rows) rows.push(row);
		else groups.set(key, [row]);
	}
	return [...groups]
		.map(([key, rows]) => ({
			key,
			variant: rows[0]?.variant ?? '',
			axis: rows[0]?.axis ?? '',
			rows: [...rows].sort(
				(a, b) =>
					a.role.localeCompare(b.role) ||
					a.writer.localeCompare(b.writer) ||
					byAnswer(a.target, b.target)
			)
		}))
		.sort((a, b) => a.key.localeCompare(b.key));
}

/** What one source proved, with its cases answer by answer. */
export interface ProvenSource {
	key: string;
	source: string;
	axis: string;
	writer: string;
	role: TrainingSource['role'];
	observes: string | null;
	last_at: string;
	right: number;
	total: number;
	/** Every answer proven for this question, by any source, so that the answers line up. */
	answers: { answer: string; right: number; wrong: number }[];
}

/** m2 before m10, yes before no, and "none" after the answers it stands beside. */
function byAnswer(a: string, b: string): number {
	const last = (answer: string) => (answer === 'none' || answer === 'false' ? 1 : 0);
	return last(a) - last(b) || a.localeCompare(b, 'en', { numeric: true });
}

/** The cases mike answered in the window, one row per source. They add up to the point's proven cases. */
export function provenSources(training: readonly TrainingSource[]): ProvenSource[] {
	const counted = training.filter((row) => (row.window_answered ?? 0) > 0);
	const answersOf = (axis: string) =>
		[...new Set(counted.filter((row) => row.axis === axis).map((row) => row.target))].sort(
			byAnswer
		);
	const groups = new Map<string, TrainingSource[]>();
	for (const row of counted) {
		const key = [row.axis, row.source, row.writer, row.role].join('/');
		groups.set(key, [...(groups.get(key) ?? []), row]);
	}
	const sum = (rows: readonly TrainingSource[], of: (row: TrainingSource) => number | undefined) =>
		rows.reduce((total, row) => total + (of(row) ?? 0), 0);
	return [...groups].flatMap(([key, rows]) => {
		const [first] = rows;
		if (first === undefined) return [];
		return [
			{
				key,
				source: first.source,
				axis: first.axis,
				writer: first.writer,
				role: first.role,
				observes: first.observes,
				last_at: rows.map((row) => row.last_at).reduce((a, b) => (a > b ? a : b)),
				right: sum(rows, (row) => row.window_answered_right),
				total: sum(rows, (row) => row.window_answered),
				answers: answersOf(first.axis).map((target) => {
					const cases = rows.filter((row) => row.target === target);
					const right = sum(cases, (row) => row.window_answered_right);
					return {
						answer: answerWord(target),
						right,
						wrong: sum(cases, (row) => row.window_answered) - right
					};
				})
			}
		];
	});
}

type Source = PointDetail['sources'][number];

/** A source with everything it reads. The same text for several questions stands once. */
export interface SourceGroup {
	key: string;
	source: string;
	writer: string;
	role: Source['role'];
	reads: { axes: string[]; observes: string; reason: string }[];
	/** The reason when it is the same for all it reads, so that it stands once. */
	reason: string | null;
}

export function sourceGroups(sources: readonly Source[]): SourceGroup[] {
	const groups = new Map<string, SourceGroup>();
	for (const { axis, source, version, writer, role, observes, reason } of sources) {
		const key = [source, version, writer, role].join('/');
		const group = groups.get(key) ?? { key, source, writer, role, reads: [], reason };
		groups.set(key, group);
		const same = group.reads.find((read) => read.observes === observes && read.reason === reason);
		if (same) same.axes.push(axis);
		else group.reads.push({ axes: [axis], observes, reason });
		if (reason !== group.reason) group.reason = null;
	}
	return [...groups.values()];
}

const REVIEWERS = ['claude', 'jev'];
const EVENTS = ['operator', 'git', 'session', 'code'];

/** The group the server names. A server that names none is read by writer, and never as proof. */
export function groupOf(label: LabelSource): LabelSource['group'] {
	if (label.group !== undefined) return label.group;
	if (REVIEWERS.includes(label.writer)) return 'agreement';
	return EVENTS.includes(label.writer) ? 'partial' : 'unknown';
}
