import { describe, expect, it } from 'vitest';
import type { WrightAction, WrightRemedy } from '$lib/api/wright';
import {
	followupFixture,
	followupLimitsFixture,
	problemFixture
} from '$lib/components/__fixtures__/wright';
import { mergeInPlace, withHeld } from './feed';
import { hashWithoutPair, pairTokenFromHash } from './pairing';
import {
	dayLabel,
	evidenceFigures,
	describeSteer,
	findingEvidenceRef,
	fixVerdict,
	followupBadge,
	followupKind,
	followupLine,
	followupMeta,
	followupTooltip,
	problemLinks,
	problemTitle,
	repairSteps,
	resourceDisplay,
	splitCode,
	groupProblemsByKind
} from './present';

describe('pairing fragment', () => {
	it('reads the token and keeps other fragment parts', () => {
		expect(pairTokenFromHash('#pair=abc123')).toBe('abc123');
		expect(pairTokenFromHash('#problem-3&pair=abc')).toBe('abc');
		expect(pairTokenFromHash('#problem-3')).toBeNull();
		expect(pairTokenFromHash('#pair=')).toBeNull();
		expect(hashWithoutPair('#problem-3&pair=abc')).toBe('#problem-3');
		expect(hashWithoutPair('#pair=abc')).toBe('');
	});
});

describe('problem links', () => {
	it('links the request, the tool and the log, and names the problem', () => {
		const links = problemLinks(
			problemFixture({
				latest_evidence: { last_request_id: 5, tool: 'Edit', file: '/log/mike.log' }
			})
		);
		expect(links.map((l) => l.text)).toEqual([
			'Problem 707',
			'Request 5',
			'Tool errors for Edit',
			'Log /log/mike.log'
		]);
		expect(links[1]?.href).toBe('/api/requests/5');
		expect(links[2]?.href).toBe('/tools?tool_name=Edit');
		expect(links[3]?.href).toBeUndefined();
	});

	it('links a request into its session when the evidence names one', () => {
		const sid = '3dcd7aa2-3126-4122-84e0-051a00751c02';
		const links = problemLinks(
			problemFixture({ latest_evidence: { last_request_id: 5, session_id: sid } })
		);
		expect(links.find((l) => l.text === 'Request 5')?.href).toBe(`/sessions/${sid}/requests/5`);
	});

	it('titles a known check plainly and an unknown one from its name', () => {
		expect(problemTitle('undelivered_mail')).toBe('Mail waiting for a seat that is not reading');
		expect(problemTitle('some_new_check')).toBe('Some new check');
	});
});

describe('resource display', () => {
	const cut = `query 123: ${'x'.repeat(120)}`;
	it('shows the full statement when it is there', () => {
		expect(resourceDisplay('SELECT 1', cut)).toEqual({ text: 'SELECT 1', title: 'SELECT 1' });
	});
	it('marks a cut query resource with an ellipsis and says the rest was not kept', () => {
		const shown = resourceDisplay(null, cut);
		expect(shown.text).toBe(`${cut}…`);
		expect(shown.title).toContain('was not kept');
	});
	it('leaves a short or non-query resource alone', () => {
		expect(resourceDisplay(null, 'query 1: SELECT 1').text).toBe('query 1: SELECT 1');
		expect(resourceDisplay(null, 'blocked_dialog').text).toBe('blocked_dialog');
	});
});

describe('problem groups', () => {
	it('groups by check, hoists shared figures and drops zeros', () => {
		const mk = (id: number, check: string, ev: Record<string, unknown>) =>
			({ id, check_name: check, latest_evidence: ev }) as never;
		const groups = groupProblemsByKind([
			mk(1, 'idle_polls', { window_hours: 0.5, calls: 3, base_calls: 0 }),
			mk(2, 'slow_queries', { calls: 1 }),
			mk(3, 'idle_polls', { window_hours: 0.5, calls: 4 })
		]);
		expect(groups.map((g) => g.check)).toEqual(['idle_polls', 'slow_queries']);
		expect(groups[0]!.shared).toEqual(['last 30 min']);
		expect(groups[1]!.shared).toEqual([]);
	});
});

describe('fix verdict', () => {
	const remedy: WrightRemedy = {
		name: 'tell_undelivered_senders',
		kind: 'notice',
		action: 'notify_undelivered_sender',
		check_name: 'x',
		enabled: true,
		daily_limit: 5,
		max_resources: 3,
		paused_at: null,
		pause_reason: null,
		actions_today: 0,
		ineffective_runs: 0
	};
	const action = (state: WrightAction['state']): WrightAction => ({
		id: Math.random(),
		remedy: remedy.name,
		problem_id: 1,
		state,
		by: 'wright',
		created_at: '2026-11-14T10:00:00Z',
		verified_at: null,
		effect: null,
		can_undo: false
	});

	it('is better when its actions cleared the problem and measuring before any', () => {
		expect(fixVerdict(remedy, [action('verified')]).label).toBe('Better');
		expect(fixVerdict(remedy, []).label).toBe('Measuring');
		expect(fixVerdict(remedy, [action('ineffective')]).label).toBe('No change');
	});

	it('says why a paused or turned-off fix is not acting', () => {
		const paused = fixVerdict({ ...remedy, paused_at: 'x', pause_reason: 'three refusals' }, []);
		expect(paused).toMatchObject({ label: 'Paused', line: 'three refusals' });
		expect(fixVerdict({ ...remedy, enabled: false, ineffective_runs: 3 }, []).label).toBe(
			'No change · off'
		);
	});
});

describe('repair steps', () => {
	it('walks prepared to healthy and stops at a failed gate', () => {
		expect(repairSteps('landed').map((s) => s.status)).toEqual([
			'done',
			'done',
			'current',
			'todo',
			'todo'
		]);
		expect(repairSteps('gate_failed').map((s) => s.status)).toEqual([
			'done',
			'current',
			'todo',
			'todo',
			'todo'
		]);
	});
});

describe('steers and evidence refs', () => {
	it('describes the closed set of steers', () => {
		expect(
			describeSteer({ type: 'pause_remedy', name: 'tell_undelivered_senders', until: 'tomorrow' })
		).toMatchObject({
			icon: 'pause',
			title: 'Paused: Tell undelivered senders',
			detail: 'Until tomorrow'
		});
		expect(describeSteer({ type: 'surprise' }).icon).toBe('other');
		expect(describeSteer({ type: 'pause_remedy', name: 'x' }).links).toEqual([]);
	});

	it('describes pinning, unpinning and the order of a cause, linking its row', () => {
		expect(describeSteer({ kind: 'pin_cause', cause_id: 19 })).toEqual({
			icon: 'pin',
			title: 'Pin cause 19',
			detail: 'A pinned cause comes before every unpinned one.',
			links: [{ text: 'Cause 19', href: '#cause-19' }]
		});
		expect(describeSteer({ kind: 'unpin_cause', cause_id: 19 }).title).toBe('Unpin cause 19');
		expect(
			describeSteer({ kind: 'set_cause_priority', cause_id: 19, priority: 12.5 })
		).toMatchObject({
			icon: 'order',
			title: 'Set the order of cause 19',
			detail: 'Ranked as 12.5 instead of by the formula.'
		});
		expect(
			describeSteer({ kind: 'set_cause_priority', cause_id: 19, priority: null })
		).toMatchObject({
			title: 'Reset the order of cause 19',
			detail: 'The formula decides its place again.'
		});
	});

	it('describes a merge and a separate, naming every cause', () => {
		expect(describeSteer({ kind: 'merge_causes', into: 19, cause_ids: [298, 307] })).toMatchObject({
			icon: 'merge',
			title: 'Merge causes 298 and 307 into 19',
			links: [
				{ text: 'Cause 19', href: '#cause-19' },
				{ text: 'Cause 298', href: '#cause-298' },
				{ text: 'Cause 307', href: '#cause-307' }
			]
		});
		expect(describeSteer({ kind: 'merge_causes', into: 19, cause_ids: [298] }).title).toBe(
			'Merge cause 298 into 19'
		);
		expect(describeSteer({ kind: 'merge_causes', into: 1, cause_ids: [2, 3, 4] }).title).toBe(
			'Merge causes 2, 3 and 4 into 1'
		);
		// A merge id is not a cause id, so there is no row to link.
		expect(describeSteer({ kind: 'separate_merge', merge_id: 5 })).toMatchObject({
			icon: 'separate',
			title: 'Separate merge 5',
			links: []
		});
	});

	it('describes grouping and ungrouping', () => {
		expect(
			describeSteer({ kind: 'group_causes', name: 'slow memory queries', cause_ids: [19, 318] })
		).toMatchObject({
			icon: 'group',
			title: 'Put causes 19 and 318 in the group slow memory queries',
			links: [
				{ text: 'Cause 19', href: '#cause-19' },
				{ text: 'Cause 318', href: '#cause-318' }
			]
		});
		expect(describeSteer({ kind: 'group_causes', name: 'mail', cause_ids: [7] }).title).toBe(
			'Put cause 7 in the group mail'
		);
		expect(describeSteer({ kind: 'ungroup_causes', cause_ids: [19, 318] }).title).toBe(
			'Take causes 19 and 318 out of their group'
		);
		expect(describeSteer({ kind: 'ungroup_causes', cause_ids: [19] }).title).toBe(
			'Take cause 19 out of its group'
		);
	});

	it('still reads a cause steer whose ids are missing or malformed', () => {
		expect(describeSteer({ kind: 'pin_cause' })).toMatchObject({ title: 'Pin causes', links: [] });
		expect(
			describeSteer({ kind: 'group_causes', name: 'x', cause_ids: [19, 'a', null] }).title
		).toBe('Put cause 19 in the group x');
	});

	it('links sessions, requests and problems, and leaves files as labels', () => {
		expect(findingEvidenceRef('session', 'abc').href).toBe('/sessions/abc');
		expect(findingEvidenceRef('problem', '4').href).toBe('#problem-4');
		expect(findingEvidenceRef('file', 'a.rs').href).toBeUndefined();
	});
});

describe('feed merge', () => {
	it('updates rows in place and holds the rows that are not on screen', () => {
		const current = [
			{ id: 2, v: 'a' },
			{ id: 1, v: 'a' }
		];
		const fetched = [
			{ id: 3, v: 'n' },
			{ id: 2, v: 'b' },
			{ id: 1, v: 'a' }
		];
		const merged = mergeInPlace(current, fetched, (r) => r.id);
		expect(merged.rows).toEqual([
			{ id: 2, v: 'b' },
			{ id: 1, v: 'a' }
		]);
		expect(merged.held).toEqual([{ id: 3, v: 'n' }]);
		expect(withHeld(merged.rows, merged.held, (a, b) => b.id - a.id).map((r) => r.id)).toEqual([
			3, 2, 1
		]);
	});
});

describe('day labels', () => {
	it('says today, yesterday, then the date', () => {
		const now = new Date(2026, 10, 14, 12, 0).getTime();
		expect(dayLabel(new Date(2026, 10, 14, 9, 0).toISOString(), now)).toBe('Today');
		expect(dayLabel(new Date(2026, 10, 13, 9, 0).toISOString(), now)).toBe('Yesterday');
		expect(dayLabel(new Date(2026, 9, 15, 9, 0).toISOString(), now)).toBe('15 Oct');
	});
});

describe('follow-ups', () => {
	const limits = followupLimitsFixture({ max_attempts: 3 });

	it('names each state and its badge', () => {
		expect(followupBadge('open')).toEqual({ label: 'Not filed', variant: 'chip-muted' });
		expect(followupBadge('handed_off').label).toBe('Being fixed');
		expect(followupBadge('stuck').variant).toBe('chip-warning');
		expect(followupBadge('fixed').variant).toBe('chip-active');
	});

	it('labels the kind, falling back to the code for a new one', () => {
		expect(followupKind('root_cause')).toBe('Why it keeps happening');
		expect(followupKind('something_new' as never)).toBe('Something new');
	});

	it('builds the meta line and leaves out an empty owner', () => {
		expect(followupMeta(followupFixture({ owning_part: 'crates/x' }))).toBe(
			'Code bug · A tool called with the wrong inputs · owned by crates/x'
		);
		expect(followupMeta(followupFixture({ owning_part: null, check_name: null }))).toBe('Code bug');
	});

	it('says the attempt limit once it is known', () => {
		const f = followupFixture({
			state: 'handed_off',
			attempts: 2,
			fixer_machine_uuid: '5e7a1c90-3b2d-4f68-9a41-d2c8e6b0f317',
			fixer_machine_name: 'omit',
			handed_off_at: null
		});
		expect(followupLine(f, limits)).toBe('omit, attempt 2 of 3.');
		expect(followupLine(f, null)).toBe('omit, attempt 2.');
	});

	it('names an unnamed fixer machine by its short uuid', () => {
		const f = followupFixture({
			state: 'handed_off',
			attempts: 1,
			fixer_machine_uuid: '5e7a1c90-3b2d-4f68-9a41-d2c8e6b0f317',
			fixer_machine_name: null,
			handed_off_at: null
		});
		expect(followupLine(f, null)).toBe('5e7a1c90, attempt 1.');
	});

	it('writes the state line for each state', () => {
		expect(followupLine(followupFixture({ state: 'open' }))).toBe('No issue yet.');
		expect(followupLine(followupFixture({ state: 'filed', issue_number: 9 }))).toBe(
			'Issue #9 is open. No session has picked it up.'
		);
		expect(followupLine(followupFixture({ state: 'stuck', attempts: 3 }))).toBe(
			'3 sessions ended without a fix. Wright has stopped trying.'
		);
		expect(followupLine(followupFixture({ state: 'stuck', attempts: 1, issue_url: null }))).toBe(
			'1 session ended without a fix. Wright has stopped trying. No issue was filed.'
		);
		expect(
			followupLine(
				followupFixture({ state: 'dropped', closed_at: null, closed_reason: 'not_planned' })
			)
		).toBe('Closed: Not planned.');
	});

	it('explains Dropped as closed as not planned and names the daily caps', () => {
		expect(followupTooltip('dropped')).toBe(
			'The GitHub issue was closed as not planned, by the fixer session or by anyone.'
		);
		expect(followupTooltip('open', limits)).toContain('at most 3 a day');
		expect(followupTooltip('filed', limits)).toContain('at most 2 a day');
		expect(followupTooltip('open')).not.toContain('at most');
	});

	it('says an open follow-up waits while the fixer queue is full, unless either budget is zero', () => {
		const open = (daily_handoffs: number, daily_filed = 3) =>
			followupTooltip('open', followupLimitsFixture({ daily_filed, daily_handoffs }));
		expect(open(2)).toMatch(
			/ It files at most 3 a day, and none while 2 or more issues wait for a fixer\.$/
		);
		expect(open(1)).toMatch(/, and none while an issue waits for a fixer\.$/);
		expect(open(0)).toMatch(/ It files at most 3 a day\.$/);
		expect(open(2, 0)).toMatch(/ It files at most 0 a day\.$/);
	});
});

describe('evidenceFigures', () => {
	it('names a figure once, keeps the window one, groups thousands and leads with four', () => {
		const figures = evidenceFigures({
			blocks_per_call: 1099607,
			window_blocks_per_call: 1099607,
			calls: 28,
			window_calls: 28,
			max_ms: 4655.7,
			mean_ms: 3278.5,
			mean_ms_since_counted: 3278.5,
			window_mean_ms: 3278.5,
			rows_per_call: 13
		});
		expect(figures.slice(0, 4)).toEqual(['mean 3.3 s', 'max 4.7 s', '28 calls', '13 rows a call']);
		expect(figures).toHaveLength(5);
		expect(figures).toContain('1,099,607 blocks a call');
	});
});

describe('evidenceFigures calls', () => {
	it('says the all-time count is the count in all, not a second count of calls', () => {
		const figures = evidenceFigures({ window_calls: 118, calls: 5061, calls_per_hour: 141.6 });
		expect(figures).toContain('118 calls');
		expect(figures).toContain('5,061 in all');
		expect(figures.filter((f) => f.endsWith('calls'))).toEqual(['118 calls']);
	});
});

describe('evidenceFigures wording', () => {
	it('says a repair stopped by its reason, and left-undone against its total', () => {
		expect(
			evidenceFigures({ repair_id: 98, state: 'gate_failed', reason: 'measured as regression' })
		).toEqual(['measured as regression']);
		expect(evidenceFigures({ left_undone: 1841, total: 2164 })).toEqual([
			'1,841 of 2,164 left undone'
		]);
		expect(resourceDisplay(null, '98', 'wright_repairs', { state: 'gate_failed' }).text).toBe(
			'Repair 98 · gate failed'
		);
	});
});

describe('evidenceFigures units', () => {
	it('puts the value first and joins failures with their sessions', () => {
		expect(evidenceFigures({ calls_per_hour: 60, rows: 511, total_ms: 166652 })).toEqual([
			'60 calls an hour',
			'511 rows',
			'total 2 min 47 s'
		]);
		expect(evidenceFigures({ failures: 20, sessions: 20, window_hours: 24 })).toEqual([
			'20 failures in 20 sessions',
			'last 24 h'
		]);
		expect(evidenceFigures({ reads_per_write: 177, left_undone: 9 })).toEqual([
			'177 reads per write',
			'9 left undone'
		]);
	});
});

describe('evidenceFigures windows and lessons', () => {
	it('writes every window key one way', () => {
		expect(evidenceFigures({ window_minutes: 60 })).toEqual(['last 60 min']);
		expect(evidenceFigures({ window_hours: 72 })).toEqual(['last 72 h']);
		expect(evidenceFigures({ window: '24 hours' })).toEqual(['last 24 h']);
		expect(evidenceFigures({ window_days: 14 })).toEqual(['last 14 days']);
	});

	it('says lessons and of_lessons as one figure', () => {
		expect(evidenceFigures({ lessons: 53, of_lessons: 267 })).toEqual(['53 of 267 lessons']);
	});
});

describe('code in evidence', () => {
	const code = (text: string): string[] =>
		splitCode(text)
			.filter((part) => part.code)
			.map((part) => part.text);

	it('cuts out the code and keeps every character of the text', () => {
		const text = '- refused: `a.rs` touches\n  **/*.rs and `b.rs`\n\n# end';
		expect(code(text)).toEqual(['`a.rs`', '`b.rs`']);
		expect(
			splitCode(text)
				.map((part) => part.text)
				.join('')
		).toBe(text);
	});

	it('keeps a quoted message with code of its own whole, and leaves a stray backtick alone', () => {
		expect(code('an earlier `needs `slug`` refusal of `mcp__%`')).toEqual([
			'`needs `slug``',
			'`mcp__%`'
		]);
		expect(splitCode('one ` here\nand ` there')).toEqual([
			{ text: 'one ` here\nand ` there', code: false }
		]);
		expect(splitCode('')).toEqual([]);
	});
});
