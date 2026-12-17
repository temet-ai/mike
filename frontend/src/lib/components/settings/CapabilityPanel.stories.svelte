<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { within, expect, userEvent } from 'storybook/test';
	import CapabilityPanel from './CapabilityPanel.svelte';
	import type { CapabilityRow } from '$lib/api/capabilities';
	import { ACTOR_WORK } from '$lib/test-support/actorWorkFixtures';

	const MIXED_ROWS: CapabilityRow[] = [
		{
			id: 'steering',
			label: 'Steering & judges',
			state: 'inert',
			detail:
				'Steering is enabled but no OpenRouter API key is configured — every evaluation fails fast and skips',
			fix: 'Set MIKE_STEERER_OPENROUTER_API_KEY (or OPENROUTER_API_KEY)'
		},
		{
			id: 'semantic_recall',
			label: 'Semantic recall',
			state: 'degraded',
			detail:
				'Embedding server at http://127.0.0.1:7997 is unreachable — recall is falling back to full-text search',
			fix: 'Check that the embedding server is running at http://127.0.0.1:7997'
		},
		{
			id: 'weasel_intercept',
			label: 'Weasel intercept',
			state: 'active',
			detail: 'Weasel intercept active — scanning responses against 42 forbidden words',
			fix: ''
		},
		{
			id: 'persistence',
			label: 'Persistence',
			state: 'off',
			detail:
				'Persistence is disabled via MIKE_PERSIST_ENABLED=0 — captures are ephemeral, nothing is stored',
			fix: 'Set MIKE_PERSIST_ENABLED=1 and restart to persist captures'
		}
	];

	const WORK_ROWS: CapabilityRow[] = [
		{
			id: 'llm_worker_lease',
			label: 'LLM worker ownership',
			state: 'degraded',
			detail:
				'Machine 90da35a7-760c-49d2-a1dd-1a4be4f48e27 holds judge_worker, rerank_nightly. Another machine holds eval (machine 3c997988-11ae-42ce-a56f-7338323be562, last heartbeat 29 s ago). Role status: knowledge_embedding is not admitted (the embedder: connection refused at http://127.0.0.1:11434); steerer is stopped.',
			fix: "See /settings/workers for each role's holder and its last record"
		},
		{
			id: 'scoped_work',
			label: 'Work per session',
			state: 'degraded',
			detail:
				'fleet_steerer: 0 refused and 26 waiting, the oldest for 15 h; 187 of 412 calls in the last day asked the same again',
			fix: "Open the row for each actor's figures; its worker record is on /settings/workers",
			work: ACTOR_WORK
		}
	];

	const { Story } = defineMeta({
		title: 'Routes/Settings/detail/CapabilityPanel',
		component: CapabilityPanel,
		tags: ['autodocs'],
		parameters: {
			docs: {
				description: {
					component:
						'Per-subsystem honesty panel on /settings: one row per subsystem showing ' +
						'its ACTUAL operational state (active/degraded/inert/off), not just whether ' +
						'its feature toggle is on. Closes the gap where a toggle reads ON but the ' +
						'subsystem behind it is silently doing nothing.'
				}
			}
		},
		argTypes: {
			capabilities: { control: false }
		}
	});
</script>

<Story
	name="Populated"
	tags={['interactive', 'data-driven']}
	args={{ capabilities: MIXED_ROWS }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);

		const rows = canvasElement.querySelectorAll('[data-testid="capability-row"]');
		await expect(rows.length, 'all four capability rows must render').toBe(4);

		for (const el of Array.from(canvasElement.querySelectorAll<HTMLElement>('*'))) {
			const radius = parseFloat(getComputedStyle(el).borderTopLeftRadius);
			await expect(radius, 'no pills: no radius above 2px').toBeLessThanOrEqual(2);
		}
		for (const row of Array.from(canvasElement.querySelectorAll('[data-state="active"]'))) {
			await expect(row.querySelector('[data-slot="status-mark"]')).toBeNull();
		}
		for (const state of ['off', 'degraded', 'inert']) {
			const row = canvasElement.querySelector(`[data-state="${state}"]`);
			await expect(row?.querySelectorAll('[data-slot="status-mark"]').length).toBe(1);
		}

		await expect(
			canvas.getByText(
				'Steering is enabled but no OpenRouter API key is configured — every evaluation fails fast and skips'
			),
			'the full steering detail string must render, unclipped'
		).toBeInTheDocument();
		await expect(
			canvas.getByText(
				'Embedding server at http://127.0.0.1:7997 is unreachable — recall is falling back to full-text search'
			),
			'the full semantic_recall detail string must render, unclipped'
		).toBeInTheDocument();

		await expect(canvas.getByText(/Set MIKE_STEERER_OPENROUTER_API_KEY/)).toBeInTheDocument();
		await expect(
			canvas.getByText(/Check that the embedding server is running/)
		).toBeInTheDocument();
		await expect(canvas.getByText(/Set MIKE_PERSIST_ENABLED=1/)).toBeInTheDocument();

		const activeRow = canvasElement.querySelector('[data-capability="weasel_intercept"]');
		await expect(activeRow?.querySelector('.cap-fix'), 'active rows render no fix line').toBeNull();
	}}
>
	{#snippet template(args)}
		<div style="max-width:640px; padding:24px; background:var(--surface-bg);">
			<CapabilityPanel {...args} />
		</div>
	{/snippet}
</Story>

<Story
	name="ScopedWorkShowsEveryActor"
	tags={['interactive', 'data-driven']}
	args={{ capabilities: WORK_ROWS }}
	play={async ({ canvasElement }) => {
		const row = within(
			canvasElement.querySelector<HTMLElement>('[data-capability="scoped_work"]')!
		);
		await expect(row.getByText('12 actors · 1 needs attention')).toBeVisible();
		await userEvent.click(row.getByRole('button', { name: /Work per session/ }));

		const table = row.getByRole('table', { name: 'Work per session' });
		const actors = Array.from(table.querySelectorAll<HTMLElement>('[data-actor]'));
		await expect(actors.map((actor) => actor.dataset.actor)).toEqual(
			ACTOR_WORK.map((actor) => actor.actor)
		);

		await expect(row.getByRole('link', { name: 'open Workers' })).toHaveAttribute(
			'href',
			expect.stringMatching(/\/settings\/workers$/)
		);
		const nameOf = (actor: HTMLElement) =>
			actor.querySelector('[data-slot="actor-name"]')!.textContent!.trim();
		await expect(actors.map(nameOf)).toEqual([
			'Turn judge',
			'Session judge',
			'Judge effect',
			'Steering intake',
			'Fleet steerer',
			'Steering delivery',
			'Turn guard label',
			'Reply label',
			'Lesson proposer',
			'Roster side call',
			'Supply verdict',
			'Knowledge catalog'
		]);

		const columns = within(table)
			.getAllByRole('columnheader')
			.map((header) => header.textContent!.trim().replace(/\s+/g, ' '));
		/** One actor's rendered figures, keyed by the header each one sits under. */
		const figuresOf = (name: string) => {
			const actor = table.querySelector<HTMLElement>(`[data-actor="${name}"]`)!;
			const cells = Array.from(actor.querySelectorAll('td'));
			return Object.fromEntries(
				cells.map((cell, at) => [columns[at], cell.textContent?.trim() ?? ''])
			);
		};
		await expect(figuresOf('turn_judge')).toEqual({
			Actor: '',
			Ready: '2',
			'Oldest ready': '12 min',
			Running: '1',
			Refused: '3',
			Waiting: '4',
			Scheduled: '17',
			'Left out': '1,184',
			Off: '0',
			Failed: '6',
			'Repeated calls': '30 of 328',
			p95: '42 s'
		});
		await expect(figuresOf('supply_verdict')).toMatchObject({
			Ready: '—',
			'Oldest ready': '—',
			Refused: '—',
			Failed: '—',
			'Repeated calls': '6 of 274',
			p95: '19 s'
		});

		const heading = (actor: HTMLElement) => actor.querySelector('th')!;
		const healthyColor = getComputedStyle(heading(actors[0]!)).color;
		for (const actor of actors) {
			if (actor.dataset.actor === 'fleet_steerer') {
				await expect(heading(actor)).toHaveTextContent(
					'refused or waiting for 15 h · asks the same again'
				);
				await expect(getComputedStyle(heading(actor)).color).not.toBe(healthyColor);
			} else {
				await expect(heading(actor).textContent!.trim()).toBe(nameOf(actor));
				await expect(getComputedStyle(heading(actor)).color).toBe(healthyColor);
			}
		}

		const scroll = table.parentElement!;
		await expect(scroll.scrollWidth, 'every column fits the page').toBeLessThanOrEqual(
			scroll.clientWidth
		);
	}}
>
	{#snippet template(args)}
		<!-- The width the settings page gives the panel at 1440. -->
		<div style="width:870px; background:var(--surface-bg);">
			<CapabilityPanel {...args} />
		</div>
	{/snippet}
</Story>
