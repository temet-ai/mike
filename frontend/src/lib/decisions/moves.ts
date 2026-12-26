import type { DecisionMove } from '$lib/api/decisions';
import { capital, formatCount } from './format';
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
	at: string;
	/** Gives the part back to who answered it before. */
	reverses: boolean;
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
	isJudge(answerer) ? `${nameOf(answerer)} matched` : 'Local model matched';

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

/** Only the newest move of a part says who decides now. An earlier one says what happened then. */
function whatOf(move: DecisionMove, newest: boolean): string {
	const part = PARTS[move.part] ?? move.part;
	const day = DAY.format(new Date(move.moved_at));
	const [to, from] = [named(move.to_answerer), named(move.from_answerer)];
	if (!newest) return `${part}: ${to} took over from ${from} on ${day}.`;
	if (move.in_force) return `${part}: decided by ${to} since ${day}, before that by ${from}.`;
	const now = named(move.decided_by ?? move.from_answerer);
	const decided = `${part}: decided by ${now}.`;
	if (isJudge(move.to_answerer)) {
		const again = move.decided_by !== undefined && !isJudge(move.decided_by);
		return `${decided} Handed back to ${to} on ${day}${again ? ' and switched on again in the settings' : ''}.`;
	}
	if (now === to) return decided;
	return `${decided} ${capital(to)} took over from ${from} on ${day} and was switched back in the settings.`;
}

/** Every move of a point in words, newest first. */
export function moveLines(moves: readonly DecisionMove[]): MoveLine[] {
	const ordered = [...moves].sort((a, b) => Date.parse(b.moved_at) - Date.parse(a.moved_at));
	const newestOf = new Map<string, DecisionMove>();
	for (const move of ordered) if (!newestOf.has(move.part)) newestOf.set(move.part, move);
	return ordered.map((move) => {
		const linked = /^https?:/.test(move.source);
		return {
			key: `${move.part}:${move.moved_at}`,
			what: whatOf(move, newestOf.get(move.part) === move),
			facts: factsOf(move),
			source: {
				text: linked ? 'The comparison' : move.source,
				href: linked ? move.source : null
			},
			at: move.moved_at,
			reverses: move.reverses === true
		};
	});
}
