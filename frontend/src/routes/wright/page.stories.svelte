<!--
Page stories for /wright. The running proxy serves the remedies, investigations, repairs and
conversation routes only after their backends deploy, so these states run the real page against
fixtures in the shapes of artifacts/2026-11-14/wright/BUILD_PLAN.md (installWrightFetch).
-->
<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import WrightPage from './+page.svelte';
	import { openDialog } from '$lib/components/__fixtures__/dialogs';
	import {
		ago,
		causeFixture,
		CONFLICT_REASON,
		emptyScenario,
		findingFixture,
		installWrightFetch,
		messageFixture,
		messages,
		normalScenario,
		openProblems,
		problemFixture,
		type TriageCall,
		type WrightScenario
	} from '$lib/components/__fixtures__/wright';
	import type { WrightProblem } from '$lib/api/wright';
	import { TRIAGE_VIEW_KEY } from '$lib/components/wright/WrightTriage.svelte';
	import { PAIR_STORAGE_KEY } from '$lib/wright/pairing';

	const { Story } = defineMeta({
		title: 'Routes/Wright',
		component: WrightPage,
		parameters: { layout: 'fullscreen' }
	});

	let posted: unknown[] = [];
	let triage: TriageCall[] = [];

	function setup(scenario: WrightScenario, paired: boolean) {
		return async () => {
			try {
				if (paired) localStorage.setItem(PAIR_STORAGE_KEY, 'story-token');
				else localStorage.removeItem(PAIR_STORAGE_KEY);
				localStorage.removeItem(TRIAGE_VIEW_KEY);
			} catch {
				// Storage blocked: the page renders unpaired.
			}
			({ posted, triage } = installWrightFetch(scenario));
			return {};
		};
	}

	const PENDING: WrightScenario = {
		...normalScenario(),
		messages: [
			...messages(),
			messageFixture({ id: 5, created_at: ago(1), body: 'Why is the checkpoint tool failing?' })
		],
		pending: true
	};

	/**
	 * A reply about five problems. 703 and 720 are open. 731, 695 and 694 have healed, and only the
	 * first is on the first page of the healed ones; the causes of 731 and 695 are still in the queue.
	 */
	const CAUSES_NAMED: WrightScenario = {
		...normalScenario(),
		open: [...openProblems(), problemFixture({ id: 720, cause_id: 21 })],
		healthy: [
			healed({ id: 731, check_name: 'log_warnings', cause_id: 23 }),
			...Array.from({ length: 60 }, (_, i) => healed({ id: 2000 + i })),
			healed({ id: 695, check_name: 'decisions_health', cause_id: 10 }),
			healed({ id: 694, check_name: 'mcp_tool_errors', cause_id: 4 })
		],
		messages: [
			messageFixture({ body: 'What did your engineer find about these five problems?' }),
			messageFixture({
				id: 2,
				author: 'wright',
				reply_to: 1,
				body: [
					'Problem 703 is mail nobody reads.',
					'**Cause: the seat ended before it read its mail.** The sender is told once a day.',
					'Problem 720 comes with a decision nobody took.',
					'**Cause: a dialog waited for an answer.** It closed by itself.',
					'Problem 731 has healed, and the same warning still comes from another machine.',
					'**Cause: the database closed idle connections.** The pool opens them again.',
					'Problem 695 has healed, and other points still fail.',
					'**Cause: the judge had no key.** Its calls were refused.',
					'Problem 694 has not failed since.',
					'**Cause: the callers sent the wrong argument name.** `find_text` takes `needle`.'
				].join('\n\n'),
				links: [703, 720, 731, 695, 694].map((id) => ({ kind: 'problem' as const, id }))
			})
		]
	};

	function healed(over: Partial<WrightProblem>): WrightProblem {
		return problemFixture({ state: 'healthy', healthy_at: ago(60), ...over });
	}

	/** What an older mike sends: the field is not in the answer at all. */
	const withoutCause = (problem: WrightProblem): WrightProblem =>
		({ ...problem, cause_id: undefined }) as unknown as WrightProblem;

	/**
	 * Cause 18 leads problem 703, and its finding 5 is about 707. Cause 30's finding 40 is about 694,
	 * which has healed and is past the loaded rows. Wright's reply links finding 5, and 99, which is gone.
	 */
	const FINDINGS_LINKED: WrightScenario = {
		...CAUSES_NAMED,
		causes: [
			...(normalScenario().causes ?? []),
			causeFixture({ cause_id: 30, problem_id: 720, check_name: 'idle_polls', finding_id: 40 })
		],
		findings: [
			findingFixture(),
			{ ...findingFixture(), id: 40, problem_id: 694, symptom: '`find_text` is sent `query`' }
		],
		messages: [
			messageFixture(),
			messageFixture({
				id: 2,
				author: 'wright',
				reply_to: 1,
				body: 'The checkpoint tool and one older fault.',
				links: [
					{ kind: 'finding', id: 5 },
					{ kind: 'finding', id: 99 }
				]
			})
		]
	};

	/** The problem lists of a cause and the single problems the page read, in order. */
	let reads: string[] = [];

	function setupCausesNamed(scenario: WrightScenario) {
		return async () => {
			await setup(scenario, true)();
			reads = [];
			const answer = globalThis.fetch;
			globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
				const read = /\/api\/wright\/(causes\/\d+\/problems|problems\/\d+)/.exec(String(input));
				if (read !== null) reads.push(read[1]!);
				return answer(input, init);
			}) as typeof fetch;
			return {};
		};
	}
</script>

<Story
	name="Empty"
	loaders={[setup(emptyScenario(), true)]}
	play={async ({ canvas }) => {
		await expect(await canvas.findByText('No conversation yet')).toBeVisible();
		await expect(canvas.getByText(/Nothing open\./)).toBeVisible();
		await expect(canvas.getByText(/Nothing to triage\./)).toBeVisible();
		await expect(canvas.getByText('Nothing done yet.')).toBeVisible();
		await expect(canvas.getByRole('button', { name: 'Send' })).toBeDisabled();
	}}
/>

<Story
	name="Open and closed problems"
	loaders={[setup(normalScenario(), true)]}
	play={async ({ canvas }) => {
		await expect(
			await canvas.findByRole('list', { name: 'A tool called with the wrong inputs' })
		).toBeVisible();
		await expect(
			canvas.getAllByText('Mail waiting for a seat that is not reading')[0]
		).toBeVisible();

		const row = within(
			canvas.getByRole('list', { name: 'A tool called with the wrong inputs' })
		).getAllByRole('listitem')[0] as HTMLElement;
		await userEvent.click(within(row).getAllByRole('button')[0]!);
		await expect(
			await within(row).findByText('work_thread_checkpoint is called without a tldr')
		).toBeVisible();
		await expect(within(row).getByRole('list', { name: 'Repair 2 progress' })).toBeVisible();

		const earlier = canvas.getByRole('button', { name: /Healthy again/ });
		await expect(earlier).toHaveAttribute('aria-expanded', 'false');
		await userEvent.click(earlier);
		await expect(await canvas.findByText("mike's own tools failing")).toBeVisible();
		await expect(canvas.getAllByText('Healthy').length).toBeGreaterThan(0);
		await userEvent.click(earlier);

		await expect(
			canvas.getAllByText('Tell undelivered senders', { selector: '.action__text' }).length
		).toBeGreaterThanOrEqual(2);
		await userEvent.click(canvas.getByRole('button', { name: /Known fixes/ }));
		await expect(
			await canvas.findByText('Tell undelivered senders', { selector: '.fix__title' })
		).toBeVisible();
		await expect(canvas.getAllByText('Paused').length).toBeGreaterThan(0);
		await userEvent.click(canvas.getByRole('button', { name: /Known fixes/ }));
	}}
/>

<Story
	name="Triage queue"
	loaders={[setup(normalScenario(), true)]}
	play={async ({ canvas }) => {
		const band = await canvas.findByRole('button', { name: /Triage queue/ });
		await waitFor(() => expect(band).toHaveTextContent('1 waiting · 5 causes'));
		const queue = canvas.getByRole('region', { name: 'Triage queue' });
		const rows = within(queue)
			.getAllByRole('listitem', { name: '' })
			.filter((li) => li.matches('[data-slot="wright-cause-row"]'));
		// The server's order is kept: waiting first, then the rest by priority.
		await expect(rows.map((li) => li.getAttribute('data-state'))).toEqual([
			'waiting',
			'found',
			'filed',
			'known_fix',
			'queued'
		]);
		await expect(within(rows[0]!).getByText('blocked_dialog')).toBeVisible();
		await expect(within(rows[0]!).getByText(/^16 problems/)).toBeVisible();
		await expect(within(rows[2]!).getByRole('link', { name: /Issue #272/ })).toHaveAttribute(
			'href',
			'https://github.com/temet-ai/mike/issues/272'
		);

		// A click opens the cause: its score, whether the engineer takes it and every open problem.
		await userEvent.click(
			within(rows[0]!).getByRole('button', { name: /Decisions health/, expanded: false })
		);
		await expect(await within(rows[0]!).findByText('How it is ranked')).toBeVisible();
		await expect(
			within(rows[0]!).getByText('The engineer takes it when it reaches the top of the queue.')
		).toBeVisible();
		const nested = await within(rows[0]!).findByRole('list', { name: /Open problems of cause/ });
		const problem = within(nested).getAllByRole('button')[0]!;
		// A problem of the cause opens to the same detail a problem row opens.
		await userEvent.click(problem);
		await expect(
			await within(rows[0]!).findByText('work_thread_checkpoint is called without a tldr')
		).toBeVisible();
	}}
/>

<Story
	name="Cause title"
	loaders={[setupCausesNamed(CAUSES_NAMED)]}
	play={async ({ canvas }) => {
		const title = (name: string): Promise<HTMLElement> => canvas.findByRole('link', { name });
		const queue = canvas.getByRole('region', { name: 'Triage queue' });
		const toggleOf = (cause: number): HTMLElement =>
			queue.querySelector<HTMLElement>(`#cause-${cause} .cause__toggle`)!;

		// Each problem names its cause, so no list and no single problem is read to find it.
		const queued = await title('Cause: the seat ended before it read its mail.');
		await waitFor(() => expect(queued).toHaveAttribute('href', '#cause-22'));
		const shared = await title('Cause: a dialog waited for an answer.');
		await expect(shared).toHaveAttribute('href', '#cause-21');
		const healedTitle = await title('Cause: the database closed idle connections.');
		await expect(healedTitle).toHaveAttribute('href', '#cause-23');
		await expect(reads).toEqual([]);

		// A title whose cause is in the queue opens it, and opens it again after it was closed.
		const toggle = toggleOf(22);
		await expect(toggle).toHaveAttribute('aria-expanded', 'false');
		await userEvent.click(queued);
		await waitFor(() => expect(toggle).toHaveAttribute('aria-expanded', 'true'));
		const cause = queue.querySelector<HTMLElement>('#cause-22')!;
		await expect(within(cause).getByText('How it is ranked')).toBeVisible();
		await waitFor(() => expect(toggle).toHaveFocus());
		await userEvent.click(toggle);
		await expect(toggle).toHaveAttribute('aria-expanded', 'false');
		await userEvent.click(queued);
		await waitFor(() => expect(toggle).toHaveAttribute('aria-expanded', 'true'));

		// A problem that shares its cause and is not the lead one: the title opens the cause as well.
		await expect(toggleOf(21)).toHaveAttribute('aria-expanded', 'false');
		await userEvent.click(shared);
		await waitFor(() => expect(toggleOf(21)).toHaveAttribute('aria-expanded', 'true'));

		// A healed problem whose cause another problem keeps in the queue: that cause opens.
		await expect(toggleOf(23)).toHaveAttribute('aria-expanded', 'false');
		await userEvent.click(healedTitle);
		await waitFor(() => expect(toggleOf(23)).toHaveAttribute('aria-expanded', 'true'));
		const band = canvas.getByRole('button', { name: /Healthy again/ });
		await expect(band).toHaveAttribute('aria-expanded', 'false');

		// One past the loaded rows is read at the click, and its cause opens too.
		await expect(reads.filter((read) => read.startsWith('problems/'))).toEqual([]);
		await userEvent.click(await title('Cause: the judge had no key.'));
		await waitFor(() => expect(toggleOf(10)).toHaveAttribute('aria-expanded', 'true'));
		await expect(reads.filter((read) => read.startsWith('problems/'))).toEqual(['problems/695']);

		// One whose cause has left the queue: its own row opens, in a band that was closed.
		await expect(band).toHaveAttribute('aria-expanded', 'false');
		await userEvent.click(await title('Cause: the callers sent the wrong argument name.'));
		const row = await waitFor(() => {
			const el = document.querySelector<HTMLElement>('#wright-band-earlier #problem-694');
			expect(el).not.toBeNull();
			return el!;
		});
		await expect(band).toHaveAttribute('aria-expanded', 'true');
		await waitFor(() =>
			expect(row.querySelector('.problem__toggle')).toHaveAttribute('aria-expanded', 'true')
		);
		await userEvent.click(band);
		await expect(band).toHaveAttribute('aria-expanded', 'false');
	}}
/>

<Story
	name="Finding link"
	loaders={[setup(FINDINGS_LINKED, true)]}
	play={async ({ canvas }) => {
		const queue = await canvas.findByRole('region', { name: 'Triage queue' });
		const linkOf = (cause: number): HTMLElement =>
			within(queue.querySelector<HTMLElement>(`#cause-${cause}`)!).getByRole('link', {
				name: /Finding/
			});
		const toggleOf = (band: string, problem: number): HTMLElement | null =>
			document.querySelector(`#wright-band-${band} #problem-${problem} .problem__toggle`);
		/** The problem's row is open and the finding in it starts in the window, marked, with the focus. */
		const onShow = async (band: string, problem: number, finding: number): Promise<void> => {
			await waitFor(() => expect(toggleOf(band, problem)).toHaveAttribute('aria-expanded', 'true'));
			const card = await waitFor(() => {
				const el = document.querySelector<HTMLElement>(
					`#wright-band-${band} #problem-${problem} #finding-${finding}`
				);
				expect(el).not.toBeNull();
				return el!;
			});
			await waitFor(() => {
				expect(card).toHaveFocus();
				const { top, bottom } = card.getBoundingClientRect();
				expect(top).toBeGreaterThanOrEqual(0);
				expect(Math.min(bottom, top + 80)).toBeLessThanOrEqual(window.innerHeight);
			});
			await expect(card).toHaveClass('detail__card--requested');
		};

		// The finding opens the problem it is about, not the one its cause leads.
		await waitFor(() => expect(queue.querySelector('#cause-18')).not.toBeNull());
		await userEvent.click(linkOf(18));
		await onShow('open', 707, 5);
		await expect(toggleOf('open', 703)).toHaveAttribute('aria-expanded', 'false');

		// It opens again after the row was closed, this time from Wright's reply.
		await userEvent.click(toggleOf('open', 707)!);
		await expect(toggleOf('open', 707)).toHaveAttribute('aria-expanded', 'false');
		const reply = canvas.getByRole('region', { name: 'Conversation' });
		await userEvent.click(within(reply).getByRole('link', { name: /Finding 5/ }));
		await onShow('open', 707, 5);

		// One whose problem has healed and is not loaded: its band opens, and its row in it.
		const band = canvas.getByRole('button', { name: /Healthy again/ });
		await expect(band).toHaveAttribute('aria-expanded', 'false');
		await userEvent.click(linkOf(30));
		await onShow('earlier', 694, 40);
		await userEvent.click(band);

		// One that is gone says so.
		await userEvent.click(within(reply).getByRole('link', { name: /Finding 99/ }));
		await expect(await canvas.findByText('Could not open finding 99')).toBeVisible();
		await expect(canvas.getByText('Wright has no finding 99.')).toBeVisible();
	}}
/>

<Story
	name="Cause title from an older mike"
	loaders={[
		setupCausesNamed({
			...CAUSES_NAMED,
			open: CAUSES_NAMED.open.map(withoutCause),
			healthy: CAUSES_NAMED.healthy.map(withoutCause)
		})
	]}
	play={async ({ canvas }) => {
		// The answers name no cause: the title opens the cause the problem leads, else its own row.
		await waitFor(() =>
			expect(
				canvas.getByRole('link', { name: 'Cause: the seat ended before it read its mail.' })
			).toHaveAttribute('href', '#cause-18')
		);
		const shared = canvas.getByRole('link', { name: 'Cause: a dialog waited for an answer.' });
		await waitFor(() => expect(shared).toHaveAttribute('href', '#problem-720'));
		await userEvent.click(shared);
		await waitFor(() =>
			expect(
				document.querySelector('#wright-band-open #problem-720 .problem__toggle')
			).toHaveAttribute('aria-expanded', 'true')
		);
		await expect(reads.filter((read) => read.startsWith('causes/'))).toEqual([]);
	}}
/>

<Story
	name="Triage queue actions"
	loaders={[setup(normalScenario(), true)]}
	play={async ({ canvas }) => {
		const band = await canvas.findByRole('button', { name: /Triage queue/ });
		await waitFor(() => expect(band).toHaveTextContent('1 waiting · 5 causes'));
		const queue = canvas.getByRole('region', { name: 'Triage queue' });
		const order = (): string[] =>
			[...queue.querySelectorAll('[data-slot="wright-cause-row"]')]
				.map((li) => li.id)
				.filter((id) => /^cause-\d+$/.test(id));
		await expect(order()).toEqual(['cause-10', 'cause-18', 'cause-21', 'cause-22', 'cause-23']);

		// Pin: the cause goes first at once, and the write carries the operator token.
		await userEvent.click(within(queue).getByRole('button', { name: 'Pin log_warnings' }));
		await waitFor(() => expect(order()[0]).toBe('cause-23'));
		await expect(within(queue.querySelector('#cause-23')!).getByText('Pinned')).toBeVisible();
		await expect(triage.at(0)).toMatchObject({
			method: 'PATCH',
			path: '/api/wright/causes/23',
			body: { pinned: true },
			authorization: 'Bearer story-token'
		});
		await userEvent.click(within(queue).getByRole('button', { name: 'Unpin log_warnings' }));
		await waitFor(() => expect(order()[0]).toBe('cause-10'));

		// Move down puts the cause between its new neighbours; Reset gives the formula back.
		await userEvent.click(
			within(queue).getByRole('button', { name: 'Move decisions_health down' })
		);
		await waitFor(() => expect(order().slice(0, 2)).toEqual(['cause-18', 'cause-10']));
		const moved = queue.querySelector('#cause-10') as HTMLElement;
		await expect(within(moved).getByText('Moved by you')).toBeVisible();
		await userEvent.click(
			within(moved).getByRole('button', { name: 'Reset the order of decisions_health' })
		);
		await waitFor(() => expect(order()[0]).toBe('cause-10'));
		await expect(within(moved).queryByText('Moved by you')).toBeNull();

		// Merge two causes, then separate one again.
		await userEvent.click(within(queue).getByRole('checkbox', { name: 'Select undelivered_mail' }));
		await userEvent.click(within(queue).getByRole('checkbox', { name: 'Select log_warnings' }));
		await userEvent.click(within(queue).getByRole('button', { name: 'Merge into' }));
		const dialog = within(await openDialog('Merge 2 causes'));
		await userEvent.click(dialog.getByRole('button', { name: 'Merge' }));
		await waitFor(() => expect(band).toHaveTextContent('1 waiting · 4 causes'));
		await expect(order()).toEqual(['cause-10', 'cause-18', 'cause-21', 'cause-22']);
		// The dialog leaves the page inert for a moment as it closes.
		await waitFor(() => expect(getComputedStyle(document.body).pointerEvents).not.toBe('none'));
		const root = queue.querySelector('#cause-22') as HTMLElement;
		await expect(within(root).getByText('1 merged')).toBeVisible();
		await userEvent.click(
			within(root).getByRole('button', { name: /Mail waiting for a seat/, expanded: false })
		);
		await userEvent.click(
			await within(root).findByRole('button', { name: 'Separate log_warnings' })
		);
		const sep = within(await openDialog('Separate this merge'));
		await userEvent.click(sep.getByRole('button', { name: 'Separate' }));
		await waitFor(() => expect(band).toHaveTextContent('1 waiting · 5 causes'));
	}}
/>

<Story
	name="Triage queue not paired"
	loaders={[setup(normalScenario(), false)]}
	play={async ({ canvas }) => {
		const queue = await canvas.findByRole('region', { name: 'Triage queue' });
		// The reason is on the page once; the rows carry none of the actions it rules out.
		await expect(
			await within(queue).findByText(/This browser is not paired, so you can read the queue/)
		).toBeVisible();
		await expect(
			within(queue).queryAllByRole('button', { name: /^(Pin|Add|Move|Reset) / })
		).toHaveLength(0);
		await expect(within(queue).queryAllByRole('checkbox')).toHaveLength(0);
		// Reading still works: the view switch and a row open.
		await userEvent.click(within(queue).getByRole('tab', { name: 'By area' }));
		await expect(within(queue).getAllByRole('heading', { level: 3 }).length).toBeGreaterThan(0);
	}}
/>

<Story
	name="Triage queue not deployed yet"
	loaders={[setup({ ...normalScenario(), causes: null }, true)]}
	play={async ({ canvas }) => {
		await expect(await canvas.findByText('A tool called with the wrong inputs')).toBeVisible();
		await expect(
			await canvas.findByText('Not in the running mike yet.', {
				selector: '#wright-band-triage p'
			})
		).toBeVisible();
		await expect(canvas.queryByRole('alert')).toBeNull();
	}}
/>

<Story
	name="Follow-ups"
	loaders={[setup(normalScenario(), true)]}
	play={async ({ canvas }) => {
		const band = await canvas.findByRole('button', { name: /Follow-ups/ });
		await waitFor(() => expect(band).toHaveTextContent('1 stuck · 6 listed'));
		const stuck = (
			await canvas.findByText('Mail to a seat that never reads is retried forever', {
				exact: false
			})
		).closest('li') as HTMLElement;
		await expect(
			within(stuck).getByText('3 sessions ended without a fix. Wright has stopped trying.')
		).toBeVisible();
		await expect(within(stuck).getByRole('link', { name: /Open issue #277/ })).toBeVisible();
		await expect(within(stuck).getByRole('link', { name: /Problem 703/ })).toHaveAttribute(
			'href',
			'#problem-703'
		);

		const show = canvas.getByRole('combobox', { name: 'Show' });
		await userEvent.selectOptions(show, 'handed_off');
		await waitFor(() =>
			expect(canvas.queryByText(/Mail to a seat that never reads is retried/)).toBeNull()
		);
		await expect(
			canvas.getByText('Raise the slow-query threshold for the capture schema')
		).toBeVisible();
		await waitFor(() => expect(band).toHaveTextContent('1 listed'));
		await userEvent.selectOptions(show, 'all');
		await expect(
			await canvas.findByText(/Mail to a seat that never reads is retried/)
		).toBeVisible();
	}}
/>

<Story
	name="Undo conflict"
	loaders={[setup({ ...normalScenario(), undo: 'conflict' }, true)]}
	play={async ({ canvas }) => {
		const undo = await canvas.findByRole('button', {
			name: /^Undo: Tell undelivered senders, action 43/
		});
		await userEvent.click(undo);
		await waitFor(() =>
			expect(canvas.getByRole('alert', { name: '' })).toHaveTextContent(
				`Couldn't undo: ${CONFLICT_REASON}`
			)
		);
	}}
/>

<Story
	name="Unpaired"
	loaders={[setup(normalScenario(), false)]}
	play={async ({ canvas }) => {
		await expect(await canvas.findByText(/This browser is not paired/)).toBeVisible();
		await expect(canvas.getByText('mike wright pair --open')).toBeVisible();
		await expect(canvas.getByRole('textbox', { name: 'Message Wright' })).toBeDisabled();
		await expect(canvas.getByRole('button', { name: 'Send' })).toBeDisabled();
		await expect(await canvas.findByRole('button', { name: /^Undo: Paused/ })).toBeDisabled();
		await expect(canvas.getByText('Paused: Tell undelivered senders')).toBeVisible();
	}}
/>

<Story
	name="Pending reply"
	loaders={[
		async () => {
			// The pairing link: the fragment holds the token once, the page keeps it and drops it.
			try {
				localStorage.removeItem(PAIR_STORAGE_KEY);
			} catch {
				// Storage blocked: the page renders unpaired.
			}
			posted = installWrightFetch(PENDING).posted;
			window.location.hash = '#pair=story-token';
			return {};
		}
	]}
	play={async ({ canvas }) => {
		await expect(await canvas.findByText('Wright is reading the evidence')).toBeVisible();
		const box = canvas.getByRole('textbox', { name: 'Message Wright' });
		await waitFor(() => expect(box).toBeEnabled());
		await userEvent.type(box, 'And the launch fixer?');
		await userEvent.click(canvas.getByRole('button', { name: 'Send' }));
		await waitFor(() => expect(posted.length).toBe(1));
		await expect(posted[0]).toMatchObject({
			body: 'And the launch fixer?',
			authorization: 'Bearer story-token'
		});
		await expect(await canvas.findByText('And the launch fixer?')).toBeVisible();
		history.replaceState(null, '', window.location.pathname + window.location.search);
	}}
/>

<Story
	name="Not deployed yet"
	loaders={[
		setup(
			{
				...normalScenario(),
				actions: null,
				remedies: null,
				messages: null,
				findings: null,
				repairs: null,
				investigations: null,
				followups: null,
				causes: null
			},
			true
		)
	]}
	play={async ({ canvas }) => {
		await expect(await canvas.findByText('The conversation is not running yet')).toBeVisible();
		await expect(
			canvas.getByText(/Wright's known fixes appear here once they are deployed/)
		).toBeVisible();
		await expect(canvas.getByText('A tool called with the wrong inputs')).toBeVisible();
		await expect(
			await canvas.findByText('Not in the running mike yet.', {
				selector: '#wright-band-followups p'
			})
		).toBeVisible();
		await expect(canvas.queryByRole('alert')).toBeNull();
	}}
/>
