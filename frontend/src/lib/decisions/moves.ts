import type { DecisionMove } from '$lib/api/decisions';
import { formatCount } from './calibration';
import { isJudge, nameOf } from './weekly';

export interface MoveFact {
	label: string;
	value: string;
}

export interface MoveLine {
	key: string;
	/** Who decides now, and since when. */
	what: string;
	/** The comparison the move rests on. Empty when none was given. */
	facts: MoveFact[];
	source: { text: string; href: string | null };
}

/** What a part decides, in words. */
const PARTS: Record<string, string> = {
	corrected: 'Whether a turn was corrected'
};

const DAY = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'long', year: 'numeric' });

const share = (right: number, labels: number) => `${((100 * right) / labels).toFixed(1)}%`;

const points = (difference: number) => {
	const rounded = (100 * difference).toFixed(1);
	return difference > 0 && Number(rounded) !== 0 ? `+${rounded}` : rounded;
};

const named = (answerer: string) =>
	isJudge(answerer) && !answerer.startsWith('local/')
		? nameOf(answerer)
		: `the local model (${nameOf(answerer)})`;

const rightLabel = (answerer: string) =>
	isJudge(answerer) ? `${nameOf(answerer)} right` : 'Local model right';

function factsOf(move: DecisionMove): MoveFact[] {
	const { labels, from_right, to_right, difference_low, difference_high } = move;
	if (
		labels === null ||
		from_right === null ||
		to_right === null ||
		difference_low === null ||
		difference_high === null
	)
		return [];
	return [
		{ label: 'Labelled turns', value: formatCount(labels) },
		{ label: rightLabel(move.to_answerer), value: share(to_right, labels) },
		{ label: rightLabel(move.from_answerer), value: share(from_right, labels) },
		{ label: 'Difference', value: `${points((to_right - from_right) / labels)} points` },
		{ label: '95% interval', value: `${points(difference_low)} to ${points(difference_high)}` }
	];
}

function whatOf(move: DecisionMove): string {
	const part = PARTS[move.part] ?? move.part;
	const day = DAY.format(new Date(move.moved_at));
	const [to, from] = [named(move.to_answerer), named(move.from_answerer)];
	if (move.in_force) return `${part}: decided by ${to} since ${day}, before that by ${from}.`;
	const now = named(move.decided_by ?? move.from_answerer);
	const decided = `${part}: decided by ${now}.`;
	if (isJudge(move.to_answerer)) {
		const again = move.decided_by !== undefined && !isJudge(move.decided_by);
		return `${decided} Handed back to ${to} on ${day}${again ? ' and switched on again in the settings' : ''}.`;
	}
	if (now === to) return decided;
	const took = to.charAt(0).toUpperCase() + to.slice(1);
	return `${decided} ${took} took over from ${from} on ${day} and was switched back in the settings.`;
}

/** The newest move of each part of a point, in words. */
export function moveLines(moves: readonly DecisionMove[]): MoveLine[] {
	return moves.map((move) => {
		const linked = /^https?:/.test(move.source);
		return {
			key: `${move.part}:${move.moved_at}`,
			what: whatOf(move),
			facts: factsOf(move),
			source: {
				text: linked ? 'The comparison' : move.source,
				href: linked ? move.source : null
			}
		};
	});
}
