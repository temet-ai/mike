import type {
	Activation,
	DecisionMove,
	Fit,
	LabelSource,
	LearnedModels,
	MachineUse,
	PointDetail,
	Requirement,
	TrainingSource
} from '$lib/api/decisions';
import { capital, formatCount, formatDate, formatPoints } from './format';
import { moveLines, type MoveLine } from './moves';
import { activationCause, answerWord, axisWord } from './words';

/** The key of a fit or a change. A mike that sends none sends ids that do not repeat. */
export const rowKey = (row: { key?: string; id: number }) => row.key ?? String(row.id);

export const sentence = (text: string) => capital(/[.!?]$/.test(text) ? text : `${text}.`);

/** What choosing a learned model or taking one out of use changed, in one line. */
export function activationText(change: Activation): string {
	const { artifact_id: now, previous_id: before, reason } = change;
	const axis = axisWord(change.axis);
	// The figures in the reason say how much better. Any other cause is named.
	const cause = change.cause === 'better' ? '' : ` ${activationCause(change.cause)}.`;
	const why = reason ? ` ${sentence(reason)}` : '';
	const takenOut =
		change.cause === 'by_hand' ? 'Taken back by hand' : activationCause(change.cause);
	if (now === null)
		return `${axis}: ${before === null ? 'the model' : `model ${before}`} taken out of use. ${takenOut}.${why}`;
	if (before === null) return `${axis}: model ${now} chosen.${cause}${why}`;
	return `${axis}: model ${now} replaced model ${before}.${cause}${why}`;
}

/** A model taken out, or an earlier one put back. */
export function isReversal(change: Activation, all: readonly Activation[]): boolean {
	if (change.artifact_id === null) return true;
	return all.some(
		(other) =>
			other !== change &&
			other.artifact_id === change.artifact_id &&
			other.axis === change.axis &&
			other.variant === change.variant &&
			Date.parse(other.at) < Date.parse(change.at)
	);
}

export interface ChangeLine {
	key: string;
	at: string;
	text: string;
	reversed: boolean;
	move: MoveLine | null;
}

/** Activations and moves in one list, newest first. */
export function changeLines(
	activations: readonly Activation[],
	moves: readonly DecisionMove[]
): ChangeLine[] {
	return [
		...activations.map((change) => ({
			key: `model:${rowKey(change)}`,
			at: change.at,
			text: activationText(change),
			reversed: isReversal(change, activations),
			move: null
		})),
		...moveLines(moves).map((move) => ({
			key: `move:${move.key}`,
			at: move.at,
			text: move.what,
			reversed: move.reverses,
			move
		}))
	].sort((a, b) => Date.parse(b.at) - Date.parse(a.at) || b.key.localeCompare(a.key));
}

/** "97.5%" */
const certainWords = (certainty: number) => `${Number((certainty * 100).toFixed(1))}%`;

/**
 * "Difference +7 points, 97.5% interval +2 to +12". Null without both shares. The interval belongs to
 * the difference that weighs mistakes by their cost, which stands beside it when it is another number.
 */
export function fitDifference(fit: Fit): string | null {
	const { before, after, gain, certainty, gain_low: low, gain_high: high } = fit;
	if (!before?.total || !after?.total) return null;
	const plain = formatPoints(after.right / after.total - before.right / before.total);
	const byCost = typeof gain === 'number' ? formatPoints(gain) : plain;
	const weighed = byCost === plain ? '' : `. With mistakes weighed by cost ${byCost}`;
	const certain = typeof certainty === 'number' ? `${certainWords(certainty)} ` : '';
	const interval =
		typeof low === 'number' && typeof high === 'number'
			? `, ${certain}interval ${formatPoints(low)} to ${formatPoints(high)}`
			: '';
	return `Difference ${plain} points${weighed}${interval}`;
}

/** "Training 20 Nov 2026 to 14 Dec 2026, tested on 14 Dec 2026 to 25 Dec 2026". Null without both spans. */
export function fitWindows(fit: Fit): string | null {
	const { from, calibration_from: set, test_from: test, to } = fit.windows ?? {};
	if (!from || !test || !to) return null;
	return `Training ${formatDate(from)} to ${formatDate(set ?? test)}, tested on ${formatDate(test)} to ${formatDate(to)}`;
}

/** How the cases were divided. Null when the fit does not say. */
export function fitCases(fit: Fit): string | null {
	const parts = (
		[
			['to train', fit.train],
			['to set its chances', fit.calibration],
			['to test', fit.test],
			['kept back', fit.reserved]
		] as const
	).flatMap(([use, cases]) => (typeof cases === 'number' ? [`${formatCount(cases)} ${use}`] : []));
	return parts.length === 0 ? null : `Cases: ${parts.join(', ')}`;
}

/** Whether this part of a fit is behind it. What the test found counts for more than the number of cases. */
export function isMet({ have, want, proof }: Requirement): boolean {
	if (proof !== null && proof !== undefined) return proof === 'proven';
	if (want === null || want === undefined) return true;
	return typeof have === 'number' && have >= want;
}

const PHASES: readonly string[] = ['train', 'calibration', 'test'];
const phaseOrder = (need: Requirement) => {
	const at = PHASES.indexOf(need.phase);
	return at === -1 ? PHASES.length : at;
};

/** The parts of a fit in the order it takes them: train, calibrate, test. */
export const byPhase = (needs: readonly Requirement[]): Requirement[] =>
	[...needs].sort((a, b) => phaseOrder(a) - phaseOrder(b));

/** The model chosen for the question a machine reports on. */
export function chosenFor(
	learned: LearnedModels,
	use: Pick<MachineUse, 'variant' | 'axis'>
): number | null {
	return (
		learned.selected?.find((s) => s.variant === use.variant && s.axis === use.axis)?.model ?? null
	);
}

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
