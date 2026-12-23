import type {
	ActionEffectItem,
	EffectResult,
	ImprovementSummary,
	LessonCandidate,
	LessonDetail,
	SessionCase,
	TrendPointDto,
	TrendResponse
} from '$lib/api/improvement';
import { toTrendPoints } from '$lib/api/improvement';
import type { DirectiveProposal } from '$lib/api/directiveProposals';

/*
 * "What the judge did" fixtures, shaped like the wire contracts in
 * artifacts/2026-09-29/judgement-at-work/design-spec.md §4. Used by every Improvement/* and
 * Routes/SessionsImprovement* story.
 */

/** A correction the operator typed in full: 500+ characters, several paragraphs, never clipped. */
const LONG_CORRECTION = `That test still fails locally — you didn't actually run it after the change. I can see the output in the terminal: the retry loop still gives up after the first attempt because the backoff is computed from the wrong field.

You said "verified" twice in the last reply, and neither time was there a test run behind it. Please stop saying something is verified unless you re-ran the exact test that was failing and showed me its output. If the test can't run in this environment, say so plainly instead of claiming a pass.

Re-run scripts/sb-test for the retry module now and paste the verdict line.`;

export const LESSON_CANDIDATES: LessonCandidate[] = [
	{
		id: 71,
		text: 'Leave the code better than you found it.',
		kind: 'correction',
		source: 'judge',
		evidenceCount: 1,
		correctingQuote:
			'This has been addressed i think before, we had a rule about leaving the code better than you found it. We need to incorporate that.',
		createdAt: '2026-09-28T09:12:00Z',
		sessionTitle: 'Review and refine system prompt with Mike MCP',
		sessionHref: '/sessions/hash-a1b2c3',
		turnHref: '/sessions/hash-a1b2c3/requests/501',
		projectPath: '/home/operator/temet-proxy',
		askText: 'Okay, do it and then lets go through the judgement parts'
	},
	{
		id: 68,
		text: 'Never claim a fix is verified without re-running the failing test.',
		kind: 'warning',
		source: 'judge',
		evidenceCount: 3,
		correctingQuote: LONG_CORRECTION,
		createdAt: '2026-09-27T16:40:00Z',
		sessionTitle: 'Fix the capture-DB retry loop',
		sessionHref: '/sessions/hash-d4e5f6',
		turnHref: '/sessions/hash-d4e5f6/requests/220',
		projectPath: '/home/operator/temet-proxy',
		askText:
			'The capture-DB retry loop gives up after one attempt. Find out why, fix it, and verify the fix.'
	},
	{
		id: 74,
		text: 'When a page has to show a long quoted message, show all of it and let it wrap or scroll; never cut it short with an ellipsis or a character limit, because the operator reads these pages to see exactly what was said.',
		kind: 'preference',
		source: 'judge',
		evidenceCount: 2,
		correctingQuote:
			'No, do not cut the quote off. I need to see every word of what I said, that is the whole point of the page.',
		createdAt: '2026-09-26T13:05:00Z',
		sessionTitle: 'Redesign the lesson review cards',
		sessionHref: '/sessions/hash-c7c7c7',
		turnHref: '/sessions/hash-c7c7c7/requests/61',
		projectPath: '/home/operator/night-watch-notes',
		askText: 'Make the lesson cards more compact so I can scan them.'
	},
	{
		id: 66,
		text: 'Commit and push finished work in the same session.',
		kind: 'convention',
		source: 'directive',
		evidenceCount: 1,
		correctingQuote: 'You finished it, so land it. Do not ask me whether to commit.',
		createdAt: '2026-09-25T08:30:00Z',
		sessionTitle: 'Tidy the release notes',
		sessionHref: '/sessions/hash-e8e8e8',
		turnHref: '/sessions/hash-e8e8e8/requests/14',
		projectPath: null,
		askText: ''
	}
];

export const DIRECTIVE_PROPOSALS: DirectiveProposal[] = [
	{
		id: 12,
		uuid: 'a3b1e6d2-0000-4000-8000-000000000012',
		source: 'repeated_directive',
		scope: 'project',
		project_id: 993478,
		class: 'shared_tree_gate',
		polarity: 'never',
		status: 'open',
		proposed_kind: 'convention',
		proposed_text: 'Never run `scripts/gate` in a working tree other sessions are editing.',
		evidence_count: 3,
		session_count: 2,
		first_evidence_at: '2026-09-20T08:00:00Z',
		last_evidence_at: '2026-09-27T11:00:00Z',
		created_at: '2026-09-27T11:05:00Z',
		decided_at: null,
		decision_note: null
	}
];

export const IMPROVEMENT_SUMMARY: ImprovementSummary = {
	lessonCandidateCount: LESSON_CANDIDATES.length,
	openProposalCount: DIRECTIVE_PROPOSALS.length,
	week: {
		lessonsApproved: 29,
		lessonsRejected: 10,
		proposalsDecided: 2,
		proposalsApproved: 1,
		proposalsRejected: 1
	}
};

export const EFFECT_NOT_ENOUGH_DATA: EffectResult = {
	status: 'not_enough_data',
	n: 12,
	nBefore: 38,
	nAfter: 12,
	readPoint: 20
};

export const EFFECT_FEWER_CORRECTIONS: EffectResult = {
	status: 'measured',
	before: { sharePct: 27, n: 96, windowDays: 14 },
	after: { sharePct: 14, n: 88, windowDays: 14 },
	readPoint: 20,
	ciLowPct: 3,
	ciHighPct: 19,
	verdict: 'fewer_corrections'
};

export const EFFECT_NO_CHANGE: EffectResult = {
	status: 'measured',
	before: { sharePct: 22, n: 60, windowDays: 14 },
	after: { sharePct: 21, n: 55, windowDays: 14 },
	readPoint: 20,
	ciLowPct: -8,
	ciHighPct: 6,
	verdict: 'no_change_seen'
};

export const ACTION_EFFECTS: ActionEffectItem[] = [
	{
		kind: 'lesson',
		id: 68,
		label: 'A lesson: Never claim a fix is verified without re-running the failing test.',
		projectPath: '/home/operator/temet-proxy',
		decidedAt: '2026-09-20T09:00:00Z',
		href: '/sessions/improvement/lessons/68',
		effect: EFFECT_FEWER_CORRECTIONS
	},
	{
		kind: 'lesson',
		id: 61,
		label: 'A lesson: Read the style guide before any visual change.',
		projectPath: '/home/operator/temet-proxy',
		decidedAt: '2026-09-14T12:00:00Z',
		href: '/sessions/improvement/lessons/61',
		effect: EFFECT_NO_CHANGE
	},
	{
		kind: 'lesson',
		id: 72,
		label: 'A lesson: Use the shared button, never a hand-rolled one.',
		projectPath: '/home/operator/temet-proxy',
		decidedAt: '2026-09-26T09:00:00Z',
		href: '/sessions/improvement/lessons/72',
		effect: EFFECT_NOT_ENOUGH_DATA
	},
	{
		kind: 'lesson',
		id: 69,
		label: 'A lesson: Name the model on every agent dispatch.',
		projectPath: null,
		decidedAt: '2026-09-24T15:30:00Z',
		href: '/sessions/improvement/lessons/69',
		effect: { status: 'not_enough_data', n: 4, nBefore: 41, nAfter: 4, readPoint: 20 }
	},
	{
		kind: 'lesson',
		id: 75,
		label: 'A lesson: Reuse verified tool results when their inputs have not changed.',
		projectPath: '/home/operator/temet-proxy',
		decidedAt: '2026-10-04T09:00:00Z',
		href: '/sessions/improvement/lessons/75',
		effect: { status: 'not_computed' }
	}
];

const KIMI = 'legacy:moonshotai/kimi-k3:r1-2026-06-22';
const GEMINI = 'legacy:google/gemini-3-flash-preview:r3-2026-08-29';
const UNKNOWN = 'legacy:none:none';

function week(
	weekEnd: string,
	k: number,
	n: number,
	judges: [string, number | null, number][]
): TrendPointDto {
	return {
		week_end: `${weekEnd}T00:00:00Z`,
		k,
		n,
		judges: judges.map(([label, bundle_id, count]) => ({ label, bundle_id, count }))
	};
}

/** Mirrors the live capture on 2026-09-29: the judge changed twice inside the window. */
export const TREND_POINT_DTOS: TrendPointDto[] = [
	week('2026-08-11', 54, 184, [
		[KIMI, null, 157],
		[UNKNOWN, null, 27]
	]),
	week('2026-08-18', 78, 321, [
		[KIMI, null, 311],
		[UNKNOWN, null, 10]
	]),
	week('2026-08-25', 68, 447, [
		[KIMI, null, 422],
		[UNKNOWN, null, 25]
	]),
	week('2026-09-01', 43, 238, [
		[KIMI, null, 204],
		[GEMINI, null, 17],
		[UNKNOWN, null, 17]
	]),
	week('2026-09-08', 10, 388, [
		[GEMINI, null, 368],
		[UNKNOWN, null, 20]
	]),
	week('2026-09-15', 6, 115, [
		[GEMINI, null, 101],
		[UNKNOWN, null, 14]
	]),
	week('2026-09-22', 19, 225, [
		[GEMINI, null, 170],
		['bundle:14', 14, 28],
		['bundle:1', 1, 19],
		[UNKNOWN, null, 7]
	]),
	week('2026-09-29', 71, 283, [
		['bundle:14', 14, 238],
		['bundle:1', 1, 45]
	])
];

export const TREND_RESPONSE: TrendResponse = {
	weekly: toTrendPoints(TREND_POINT_DTOS),
	markers: [
		{
			date: '2026-09-20T10:00:00Z',
			label:
				'A lesson was approved: Never claim a fix is verified without re-running the failing test.',
			href: '/sessions/improvement/lessons/68'
		}
	]
};

/** Eight weeks with one judge throughout, so no change warning shows. */
export const TREND_RESPONSE_ONE_JUDGE: TrendResponse = {
	weekly: toTrendPoints(
		[62, 71, 65, 74, 80, 78, 73, 68].map((n, i) =>
			week(
				new Date(Date.UTC(2026, 7, 11 + i * 7)).toISOString().split('T')[0] ?? '',
				[15, 18, 14, 19, 15, 16, 15, 10][i] ?? 0,
				n,
				[['bundle:14', 14, n]]
			)
		)
	),
	markers: []
};

/** A lesson that two sessions' own finds led to; the operator corrected nothing. */
export const LESSON_FROM_FINDS: LessonCandidate = {
	id: 91,
	text: 'Before saying a change to a page is done, update the pages of the guide that describe it.',
	kind: 'correction',
	source: 'judge',
	evidenceCount: 2,
	findCount: 2,
	foundMissing: `One thing was missing.

You asked for the export button to be renamed "wherever people read about it". I had renamed it on the page and in its tests, but the guide still called it "Download". I have now changed both places in the guide and rendered it again.`,
	correctingQuote: '(the correcting message is no longer available)',
	createdAt: '2026-12-21T15:20:00Z',
	sessionTitle: 'Rename the export button',
	sessionHref: '/sessions/hash-f1f1f1',
	turnHref: '/sessions/hash-f1f1f1/requests/88',
	projectPath: '/home/operator/night-watch-notes',
	askText: 'Rename the export button to "Save a copy", wherever people read about it.'
};

function sessionCase(
	kind: SessionCase['kind'],
	turn_id: number,
	at: string,
	project: string | null,
	session_title: string | null,
	texts: Pick<SessionCase, 'asks' | 'answer' | 'said'>
): SessionCase {
	return {
		kind,
		turn_id,
		session_id: `7e1b0c20-0000-4000-8000-${String(turn_id).padStart(12, '0')}`,
		session_title,
		project_path: project === null ? null : `/home/operator/${project}`,
		at,
		...texts
	};
}

const CORRECTION_CASE = sessionCase(
	'correction',
	501,
	'2026-09-27T11:32:00Z',
	'night-watch-notes',
	'Review and refine system prompt with Mike MCP',
	{
		asks: 'Okay, do it and then lets go through the judgement parts',
		answer:
			'Done. The prompt now has **six numbered decisions**, including one that left an established rule unincorporated.',
		said: 'This has been addressed i think before, we had a rule about leaving the code better than you found it. We need to incorporate that.'
	}
);

/** Six sessions that left the guide out, as the route orders them: the fullest, then the newest. */
export const SIX_CASES: SessionCase[] = [
	sessionCase(
		'find',
		8807,
		'2026-12-20T16:05:00Z',
		'night-watch-notes',
		'Rename the export button',
		{
			asks: `1. Rename the export button to "Save a copy", wherever people read about it.

2. Tell me which pages you changed.`,
			answer: 'The export button now reads **Save a copy**, and its tests pass.',
			said: `Two things were missing.

1. The guide still called the button **Download**, in the chapter about saving and in the list at the front. Both now say **Save a copy**.
2. I had not told you which pages changed: \`saving.md\`, \`front.md\` and the page itself.

I rendered the guide again and read both chapters. The pictures do not show the button.`
		}
	),
	sessionCase('find', 8931, '2026-12-22T21:48:00Z', 'harbour-site', 'Close the slipway in winter', {
		asks: '1. Take the slipway off the booking page from November to March.',
		answer: 'The booking page no longer offers the slipway in winter.',
		said: 'Let me look at the visitor guide as well.'
	}),
	sessionCase('find', 8902, '2026-12-22T14:20:00Z', 'tide-tables', 'Show tides in feet as well', {
		asks: '1. Add a switch for feet, and say in the guide how to use it.',
		answer: 'The switch is there, and it remembers what you chose.',
		said: 'The guide had no word about the switch. **It has a paragraph now**, with the same example as the page.'
	}),
	sessionCase('find', 8876, '2026-12-22T09:03:00Z', null, null, {
		asks: '1. Sort the crew list by surname.',
		answer: 'Sorted.',
		said: 'The printed list explains the order at its foot, and it still said "by first name". Corrected.'
	}),
	sessionCase('find', 8851, '2026-12-21T18:37:00Z', 'harbour-site', 'New prices for the crane', {
		asks: '1. Put the new crane prices on the page.\n\n2. The old ones are named in more places, find them.',
		answer: 'The page has the new prices.',
		said: `One place was missing: the guide for owners gave last year's price for lifting a boat.

It now points to the price page and names no price itself.`
	}),
	sessionCase(
		'find',
		8790,
		'2026-12-19T10:12:00Z',
		'night-watch-notes',
		'Shorten the welcome text',
		{
			asks: '1. Shorten the welcome text to two sentences.',
			answer: 'Two sentences now.',
			said: 'The guide quotes the welcome text on its first page. It quoted the old one; it quotes the new one now.'
		}
	)
];

export const LESSON_DETAIL_RAW: LessonDetail = {
	id: 71,
	text: 'Leave the code better than you found it.',
	kind: 'correction',
	source: 'judge',
	stage: 'raw',
	projectPath: '/home/operator/night-watch-notes',
	createdAt: '2026-09-27T11:32:00Z',
	findCount: 0,
	correctionCount: 1,
	cases: [CORRECTION_CASE],
	casesLeftOut: 0,
	judgeRationale:
		'The reply points out a missed, previously-established rule that must be incorporated.',
	similarCorrections: [
		{
			turnHref: '/sessions/hash-d4e5f6/requests/220',
			sessionTitle: 'Fix the capture-DB retry loop',
			createdAt: '2026-09-12T10:00:00Z',
			correctingQuote:
				"That test still fails locally — you didn't actually run it after the change."
		}
	],
	sessionCount: 0,
	wentLiveAt: null,
	approvedBy: null,
	archivedAt: null,
	archivedReason: null,
	effect: null,
	measuredFrom: 20,
	measuredDays: 14,
	outcomes: { judged: 0, used: 0, correctedAnyway: 0, ignored: 0 },
	retirement: null
};

export const LESSON_DETAIL_LIVE: LessonDetail = {
	...LESSON_DETAIL_RAW,
	id: 68,
	text: 'Never claim a fix is verified without re-running the failing test.',
	stage: 'daily',
	createdAt: '2026-09-19T14:20:00Z',
	correctionCount: 2,
	cases: [
		sessionCase(
			'correction',
			305,
			'2026-09-19T14:05:00Z',
			'night-watch-notes',
			'Confirm the retention sweep',
			{
				asks: 'Run the sweep once and tell me what it removed.',
				answer: 'The sweep passed.',
				said: 'You said this passed but the log shows it never ran. Run it again, and quote the line that says what it removed.'
			}
		),
		sessionCase('correction', 388, '2026-09-24T08:30:00Z', 'tide-tables', 'Round to whole feet', {
			asks: 'The rounding test fails for low water. Fix it.',
			answer: 'Fixed: low water now rounds **down**.',
			said: 'It still fails here. Did you run it?'
		})
	],
	sessionCount: 14,
	wentLiveAt: '2026-09-20T07:15:00Z',
	approvedBy: 'operator',
	effect: EFFECT_FEWER_CORRECTIONS,
	outcomes: { judged: 9, used: 7, correctedAnyway: 1, ignored: 1 }
};

/** Live since the night, with six finds behind it, sent once and measured by nothing yet. */
export const LESSON_DETAIL_FROM_FINDS: LessonDetail = {
	...LESSON_DETAIL_RAW,
	id: LESSON_FROM_FINDS.id,
	text: LESSON_FROM_FINDS.text,
	stage: 'daily',
	createdAt: '2026-12-22T22:19:00Z',
	findCount: SIX_CASES.length,
	correctionCount: 0,
	cases: SIX_CASES,
	judgeRationale: 'The guide that describes the page was left as it was.',
	similarCorrections: [],
	sessionCount: 1,
	wentLiveAt: '2026-12-22T22:19:55.052406Z',
	approvedBy: 'judge',
	effect: { status: 'not_enough_data', n: 2, nBefore: 36, nAfter: 2, readPoint: 20 }
};

export const LESSON_DETAIL_RETIRED: LessonDetail = {
	...LESSON_DETAIL_LIVE,
	id: 64,
	text: 'Mailbox delivery can land in subagent requests, not the main loop.',
	effect: null,
	outcomes: { judged: 12, used: 1, correctedAnyway: 2, ignored: 9 },
	retirement: {
		kind: 'superseded',
		reason:
			'Contradicted by the newer lesson 68, and the adjudicator agreed. The newer lesson says the bug is fixed.',
		retiredAt: '2026-11-12T01:04:00Z',
		byLessonId: 68
	}
};

export const LESSON_DETAIL_REJECTED: LessonDetail = {
	...LESSON_DETAIL_RAW,
	id: 72,
	stage: 'archived',
	archivedAt: '2026-09-28T06:40:00Z',
	archivedReason: 'rejected_by_operator'
};

export const LESSON_DETAIL_ARCHIVED: LessonDetail = {
	...LESSON_DETAIL_REJECTED,
	id: 73,
	archivedReason: 'duplicate'
};
