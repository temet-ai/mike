/** The parts of a decision's page with one question. */
export type RecordPart = 'facts' | 'answers' | 'use' | 'leftOut' | 'evidence';

/** The height of each part at half the panel's width. `allFacts` is that of the facts without their scroll box. */
export type PartHeights = Record<RecordPart | 'allFacts', number>;

export interface Arrangement {
	/** Two columns that stand side by side. */
	left: RecordPart[];
	right: RecordPart[];
	/** Below them, over the full width. */
	wide: RecordPart[];
	/** The facts scroll in a box as high as the column beside them. */
	filled: boolean;
}

/** Between these heights of the column beside them, facts are comfortable to read in a box of that height. */
const FILL_FROM = 480;
const FILL_TO = 900;
/** The hole, in pixels, that a part has to save before it takes the full width. */
const WIDE_COST = 40;

const LONG: RecordPart[] = ['facts', 'answers'];
const SHORT: RecordPart[] = ['use', 'leftOut', 'evidence'];
const WIDE: RecordPart[][] = [[], ['answers'], ['facts'], LONG];

export const SIDE_BY_SIDE: Arrangement = {
	left: ['facts'],
	right: ['answers', ...SHORT],
	wide: [],
	filled: false
};

/** A decision whose text is held back has no facts to show. */
export const WITHOUT_FACTS: Arrangement = {
	left: ['answers'],
	right: [...SHORT],
	wide: [],
	filled: false
};

/** The arrangement of the parts that leaves the smallest hole under the shorter column. */
export function arrange(heights: PartHeights, hasFacts = true): Arrangement {
	const total = (parts: RecordPart[]) => parts.reduce((sum, part) => sum + heights[part], 0);
	const beside = total(SIDE_BY_SIDE.right);
	if (hasFacts && beside >= FILL_FROM && beside <= FILL_TO && heights.allFacts > beside)
		return { ...SIDE_BY_SIDE, filled: true };

	const present = LONG.filter((part) => hasFacts || part !== 'facts');
	let best = hasFacts ? SIDE_BY_SIDE : WITHOUT_FACTS;
	let least = Infinity;
	for (const wide of WIDE.filter((parts) => parts.every((part) => present.includes(part)))) {
		// Facts stand left of the answers; the short parts go to either side.
		const long = present.filter((part) => !wide.includes(part));
		for (let choice = 0; choice < 2 ** SHORT.length; choice += 1) {
			const goesLeft = (i: number) => (choice & (1 << i)) !== 0;
			const left = [...long.filter((_, i) => i === 0), ...SHORT.filter((_, i) => goesLeft(i))];
			const right = [...long.filter((_, i) => i > 0), ...SHORT.filter((_, i) => !goesLeft(i))];
			if (left.length === 0 || right.length === 0) continue;
			const hole = Math.abs(total(left) - total(right)) + WIDE_COST * wide.length;
			if (hole >= least) continue;
			least = hole;
			best = { left, right, wide, filled: false };
		}
	}
	return best;
}
