import type {
	AnswererWeek,
	DecisionPointRow,
	DecisionMove,
	DecisionsCalibration,
	LessonHoldsWeek,
	LocalAnswerWeek
} from '$lib/api/decisions';
import { POINTS, WEEKS, realWeekly } from './weekly';

/** Modes nobody has set: the capture database has every point on. */
const MADE_UP_MODES: Record<string, string> = {
	weasel_after: 'off',
	gate_blame: 'off',
	topic_merge: 'shadow'
};

/** A second answerer beside Jev. No such model has answered yet. */
function madeUpSecondAnswerer(): AnswererWeek[] {
	const week = (at: number, calls: number, labels: number, right: number): AnswererWeek => ({
		answerer: 'made-up/learned',
		week: WEEKS[at] as string,
		calls,
		latency_p50_ms: 0.4,
		writers: { git: labels },
		checked: labels,
		checked_right: right,
		labelled: labels,
		labelled_right: right,
		unsure: 0,
		unsure_right: 0
	});
	return [week(3, 1118, 112, 103), week(4, 2117, 136, 123)];
}

/** The first day mike's own model answered and wrote the verdicts its labels are drawn from. */
function ownModelWeek(): AnswererWeek {
	return {
		answerer: 'local/qwen3-4b-decisions-2',
		week: WEEKS[7] as string,
		calls: 62,
		latency_p50_ms: 212,
		writers: { claude: 4, our_model: 3 },
		checked: 4,
		checked_right: 3,
		labelled: 4,
		labelled_right: 3,
		unsure: 0,
		unsure_right: 0
	};
}

/** Labels written only for turns Jev was unsure of: week in WEEKS, labels, right. */
const MADE_UP_UNSURE: [week: number, labels: number, right: number][] = [
	[4, 6, 4],
	[5, 41, 27],
	[6, 14, 8]
];

/** Jev and a local model on the same turns. No local model has answered yet. */
function madeUpLocalAnswers(): LocalAnswerWeek[] {
	const both = (
		at: number,
		answered: number,
		[checked, jevRight, localRight]: [number, number, number],
		[unsure, jevUnsureRight, localUnsureRight]: [number, number, number]
	): LocalAnswerWeek[] => {
		const same = { week: WEEKS[at] as string, answered, checked, unsure };
		return [
			{
				...same,
				answerer: 'jev',
				latency_p50_ms: 512,
				checked_right: jevRight,
				unsure_right: jevUnsureRight
			},
			{
				...same,
				answerer: 'made-up/small-judge-1',
				latency_p50_ms: 94,
				checked_right: localRight,
				unsure_right: localUnsureRight
			}
		];
	};
	return [
		...both(6, 640, [68, 55, 55], [14, 9, 10]),
		...both(7, 310, [0, 0, 0], [0, 0, 0]).map((a) => ({
			...a,
			decided: a.answerer === 'jev' ? 24 : 286
		}))
	];
}

/** The figures of the batch of 26 December 2026. The model's name and the day are made up. */
export const MADE_UP_MOVE: DecisionMove = {
	part: 'corrected',
	from_answerer: 'jev',
	to_answerer: 'made-up/small-judge-1',
	labels: 1200,
	from_right: 946,
	to_right: 992,
	difference_low: 0.0124,
	difference_high: 0.0641,
	source: 'https://example.com/comparison',
	moved_at: '2026-12-22T08:15:00Z',
	in_force: true
};

const MADE_UP_HOLDS: LessonHoldsWeek[] = [
	{ week: WEEKS[3] as string, let_through: 31, judged: 28, right: 19 },
	{ week: WEEKS[4] as string, let_through: 40, judged: 38, right: 30 },
	{ week: WEEKS[5] as string, let_through: 36, judged: 9, right: 6 },
	{ week: WEEKS[6] as string, let_through: 12, judged: 0, right: 0 }
];

function weeklyOf(point: string): AnswererWeek[] {
	const weekly = realWeekly(point);
	if (point === 'lesson_supply') return [...weekly, ownModelWeek()];
	if (point === 'session_judge') return [...weekly, ...madeUpSecondAnswerer()];
	if (point !== 'turn_judge') return weekly;
	return weekly.map((w) => {
		const made = MADE_UP_UNSURE.find(([at]) => WEEKS[at] === w.week);
		return made ? { ...w, unsure: made[1], unsure_right: made[2] } : w;
	});
}

function rowOf([point, label, area]: (typeof POINTS)[number]): DecisionPointRow {
	const fleet = point.startsWith('fleet_');
	return {
		point,
		label,
		area,
		mode: MADE_UP_MODES[point] ?? 'on',
		mode_source: fleet ? 'fleet definition (decisions key, default on)' : 'setting',
		weekly: weeklyOf(point),
		local_answers: point === 'turn_judge' ? madeUpLocalAnswers() : [],
		moves: point === 'turn_judge' ? [MADE_UP_MOVE] : []
	};
}

/** The same labels, told apart as the server does since the split: Claude's on one side, later events on the other. */
function splitLabels(week: AnswererWeek): AnswererWeek {
	const { claude = 0, operator = 0, git = 0, session = 0, code = 0 } = week.writers;
	const events = operator + git + session + code;
	const rightOf = (total: number) =>
		week.checked === 0 ? 0 : Math.round((total * week.checked_right) / week.checked);
	return {
		...week,
		claude: { right: rightOf(claude), total: claude },
		events: { right: rightOf(events), total: events }
	};
}

/** What a server that splits the weekly labels sends. */
export function splitCalibrationFixture(layerOn = true): DecisionsCalibration {
	const report = calibrationFixture(layerOn);
	return {
		...report,
		points: report.points
			.filter((row) => row.label !== null)
			.map((row) => ({ ...row, weekly: row.weekly?.map(splitLabels) }))
	};
}

export function calibrationFixture(layerOn = true): DecisionsCalibration {
	return {
		layer: layerOn
			? { on: true, reason: null }
			: { on: false, reason: 'off: the decisions toggle is off' },
		window_days: 14,
		weeks: WEEKS,
		lesson_holds: MADE_UP_HOLDS,
		points: POINTS.map(rowOf)
	};
}
