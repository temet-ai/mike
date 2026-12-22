import type { FinishChecksResponse, FinishCheckWeek, LeftOutFind } from '$lib/api/improvement';

/*
 * "What sessions had left out" fixtures. Every session, ask and answer is made up.
 */

const WEEK_STARTS = [
	'2026-09-30',
	'2026-10-07',
	'2026-10-14',
	'2026-10-21',
	'2026-10-28',
	'2026-11-04',
	'2026-11-11',
	'2026-11-18',
	'2026-11-25',
	'2026-12-02',
	'2026-12-09',
	'2026-12-16'
];

/** `[checks, finds]` for the newest weeks, oldest first; the weeks before them had no check. */
function weeksWith(newest: [checks: number, finds: number][]): FinishCheckWeek[] {
	const quiet = WEEK_STARTS.length - newest.length;
	return WEEK_STARTS.map((week_start, i) => {
		const [checks, finds] = newest[i - quiet] ?? [0, 0];
		return { week_start, checks, finds };
	});
}

function find(
	turn_id: number,
	at: string,
	project: string,
	session_title: string | null,
	asks: string,
	missing: string
): LeftOutFind {
	return {
		turn_id,
		session_id: `5d2c0a10-0000-4000-8000-${String(turn_id).padStart(12, '0')}`,
		session_title,
		project_id: 1,
		project_path: `/home/operator/${project}`,
		at,
		asks,
		missing
	};
}

const BOOKING = find(
	9107,
	'2026-12-22T14:05:00Z',
	'harbour-site',
	'Rename the booking button and update the guide',
	`1. Rename the "Send" button on the booking form to "Book a berth", and keep the icon.

2. Update the visitor guide where it mentions the old name. Look at the pictures too, they still show it.

3. Tell me which pages you changed.

Asked earlier in this session, shortened:
- Add a berth map to the booking form`,
	`Two things were missing.

1. The button was renamed, but the visitor guide still said **Send** in its second section. It now says **Book a berth**.
2. The pictures in the guide still showed the old button. I took both again and replaced them.

I had also not told you which pages changed: \`booking.md\`, \`arrival.md\` and the form itself.`
);

const TIDES = find(
	9088,
	'2026-12-21T09:40:00Z',
	'tide-tables',
	'Tide table for March is off by an hour after the clocks change, and the printed sheet has to match the page',
	`1. The March table is an hour off after the clocks change. Fix it, and check April as well.`,
	`April had not been checked. It had the same fault from the first to the third, and both months now follow the harbour's own clock.`
);

const UNTITLED = find(
	9051,
	'2026-12-18T17:22:00Z',
	'harbour-site',
	null,
	`1. Send the note about the winter opening hours to the whole crew.`,
	`The note was written but never sent. It is sent now, and the crew list had one address that no longer works: the one for the old boat yard.`
);

const LONG_ASKS = Array.from(
	{ length: 14 },
	(_, i) =>
		`${i + 1}. For pier ${i + 1}, compare the mooring prices on the page with the printed sheet, correct the page where they differ, and write down which one was wrong and since when.`
).join('\n\n');

const LONG_MISSING = [
	'Nine of the fourteen piers had not been compared with the printed sheet. What I found when I did it:',
	...Array.from(
		{ length: 9 },
		(_, i) =>
			`### Pier ${i + 6}\n\nThe page gave last year's price for boats over ten metres. The printed sheet is right, and the page has been wrong since the spring update.\n\n- Corrected the price for **short stays** and for **winter storage**.\n- The note under the table named a contact who has left; it now names the harbour office.\n- Checked the total in the example, which was worked out from the old price: \`example_total(pier_${i + 6}, 12.5, "winter")\` now matches the sheet.`
	),
	'The list of which one was wrong and since when was missing as well. It is in `docs/mooring-prices-2026-corrections-and-where-they-came-from.md`, one line for each pier.'
].join('\n\n');

const VERY_LONG = find(
	9120,
	'2026-12-22T16:48:00Z',
	'harbour-site',
	'Compare every mooring price with the printed sheet',
	LONG_ASKS,
	LONG_MISSING
);

function response(
	newest: [checks: number, finds: number][],
	found: LeftOutFind[],
	next_before: number | null = null
): FinishChecksResponse {
	const weeks = weeksWith(newest);
	const checks = weeks.reduce((sum, week) => sum + week.checks, 0);
	const finds = weeks.reduce((sum, week) => sum + week.finds, 0);
	return {
		days: 84,
		since: '2026-09-30T00:00:00Z',
		until: '2026-12-23T00:00:00Z',
		checks,
		finds,
		weeks,
		projects: [],
		found,
		next_before
	};
}

export const WEEK_WITH_FINDS = response(
	[
		[64, 51],
		[112, 80],
		[71, 44],
		[39, 27]
	],
	[BOOKING, TIDES, UNTITLED],
	9051
);

export const OLDER_FIND = find(
	9002,
	'2026-12-15T11:10:00Z',
	'tide-tables',
	'Print the winter sheet',
	`1. Print the winter sheet on one page.`,
	`The sheet still ran onto a second page. The legend is smaller now and it fits.`
);

/** An answer that puts everything in its first paragraph, so the row's line wraps. */
export const LONG_FIRST_LINE = find(
	9001,
	'2026-12-14T08:15:00Z',
	'harbour-site',
	'Move the winter opening hours to their own page',
	`1. Move the winter opening hours to their own page, and link it from every page that names them.`,
	`The hours are on their own page, but three of the five pages that name them did not link to it yet: the arrival page still repeated the old hours in its first paragraph, the booking page linked to a heading that has moved, and the printed visitor guide named a date that was only true last winter, so a visitor who came in January would have found the harbour office closed.

The sheet by the gate names the hours as well. I had not looked at it; it is right.`
);

export const WEEK_WITH_NONE = response(
	[
		[18, 3],
		[12, 0]
	],
	[
		OLDER_FIND,
		{ ...TIDES, turn_id: 8990, at: '2026-12-12T09:40:00Z' },
		{ ...UNTITLED, turn_id: 8981, at: '2026-12-10T17:22:00Z' }
	]
);

export const NO_CHECKS = response([], []);

export const LONG_FIND = response([[5, 1]], [VERY_LONG]);
