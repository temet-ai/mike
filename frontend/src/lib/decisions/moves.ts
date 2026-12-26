import type { DecisionMove } from '$lib/api/decisions';
import { formatCount } from './calibration';
import { JEV, nameOf } from './weekly';

export interface MoveLine {
	key: string;
	/** What the move handed over, and to whom. */
	what: string;
	/** The comparison it rests on, or null when none was given. */
	figures: string | null;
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

function figuresOf(move: DecisionMove): string | null {
	const { labels, from_right, to_right, difference_low, difference_high } = move;
	if (
		labels === null ||
		from_right === null ||
		to_right === null ||
		difference_low === null ||
		difference_high === null
	)
		return null;
	const [to, from] = [nameOf(move.to_answerer), nameOf(move.from_answerer)];
	return `Right on ${formatCount(labels)} labelled turns: ${to} ${share(to_right, labels)}, ${from} ${share(from_right, labels)}. Difference ${points((to_right - from_right) / labels)} points (95% interval ${points(difference_low)} to ${points(difference_high)}).`;
}

/** The newest move of each part of a point, in words. */
export function moveLines(moves: readonly DecisionMove[]): MoveLine[] {
	return moves.map((move) => {
		const part = PARTS[move.part] ?? move.part;
		const day = DAY.format(new Date(move.moved_at));
		const to = nameOf(move.to_answerer);
		const from = nameOf(move.from_answerer);
		return {
			key: `${move.part}:${move.moved_at}`,
			what: move.in_force
				? `${part}: decided by ${to} since ${day}, before that by ${from}.${move.to_answerer === JEV ? '' : ' If it gives no answer in time, Jev decides.'}`
				: `${part}: handed from ${from} to ${to} on ${day}, and since then switched back in the settings.`,
			figures: figuresOf(move),
			source: {
				text: /^https?:/.test(move.source) ? 'The comparison' : move.source,
				href: /^https?:/.test(move.source) ? move.source : null
			}
		};
	});
}
