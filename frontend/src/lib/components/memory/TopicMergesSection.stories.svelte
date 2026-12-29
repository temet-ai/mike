<!--
The pairs of topics as the memory page shows them: one is merged and taken back, one is refused, one
gets no answer, one is stored although its answer was lost, and one cannot read its lessons. No answer
may move the pair below it.
-->
<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import { NoAnswerError } from '$lib/api/decisions';
	import type { TopicMerge, TopicMergeLesson } from '$lib/api/lessonFiling';
	import TopicMergesSection from './TopicMergesSection.svelte';
	import { statusAfter, type TopicMergeView } from './topicMergeWords';

	const LONG_FROM = 'drying-racks-and-shelves-in-the-back-workshop';
	const LONG_TO = 'drying-racks-and-shelving-in-the-rear-studios';
	const REFUSED = 'mike keeps its lessons in a local file now, so nothing was stored';
	const DAY = 86_400_000;

	const daysAgo = (days: number) => new Date(Date.now() - days * DAY).toISOString();

	function pair(id: number, over: Partial<TopicMerge>): TopicMerge {
		return {
			id,
			project_id: 1,
			from_topic: 'kiln-firing',
			to_topic: 'kiln-firings',
			status: 'suggested',
			found_by: 'shared_words',
			probability: 0.82,
			lessons: 0,
			decided_by: 'mike',
			created_at: daysAgo(id),
			decided_at: daysAgo(id),
			project_path: '/work/pottery',
			from_lessons: 2,
			to_lessons: 3,
			...over
		};
	}

	const PAIRS: TopicMerge[] = [
		pair(1, {}),
		pair(2, {
			from_topic: LONG_FROM,
			to_topic: LONG_TO,
			found_by: 'meaning',
			probability: 0.74,
			from_lessons: 1,
			to_lessons: 74
		}),
		pair(3, { from_topic: 'glaze-test', to_topic: 'glaze-tests', found_by: 'same_name' }),
		pair(4, { from_topic: 'clay-order', to_topic: 'suppliers', found_by: 'meaning' }),
		pair(5, { from_topic: 'open-day', to_topic: 'open-days', probability: null }),
		pair(6, { from_topic: 'wheel-repair', to_topic: 'wheel-upkeep', found_by: 'meaning' }),
		pair(7, {
			from_topic: 'price-list',
			to_topic: 'price-lists',
			status: 'merged',
			found_by: 'same_name',
			probability: 0.94,
			lessons: 2,
			from_lessons: 0
		}),
		pair(8, { from_topic: 'packing', to_topic: 'shipping', status: 'kept_apart' }),
		pair(9, { from_topic: 'courses', to_topic: 'course-dates', status: 'undone', lessons: 2 })
	];
	for (const decided of PAIRS.slice(7)) decided.decided_by = 'operator';

	const TEXTS = [
		'Let the kiln fall below `60 °C` before it is opened. A warm shelf cracks when cold air reaches it, and the pots on it crack with it.',
		'Write the cone and the hold time on the firing sheet before the firing starts, not after it.',
		'Test a new glaze on three tiles:\n\n- one flat\n- one upright\n- one over an edge'
	];

	function lessonsOf(merge: TopicMerge): TopicMergeLesson[] {
		const merged = merge.status === 'merged';
		const fromCount = merged ? merge.lessons : merge.from_lessons;
		return Array.from({ length: fromCount + merge.to_lessons }, (_, i) => {
			const isFrom = i < fromCount;
			return {
				id: merge.id * 1000 + i,
				topic: isFrom && !merged ? merge.from_topic : merge.to_topic,
				kind: i % 2 === 0 ? 'convention' : 'correction',
				text: TEXTS[i % TEXTS.length]!,
				created_at: daysAgo(20 + i),
				moved: isFrom && merged
			};
		});
	}

	function json(body: unknown, status = 200): Response {
		return new Response(JSON.stringify(body), {
			status,
			headers: { 'content-type': 'application/json' }
		});
	}

	let stored: TopicMerge[] = [];

	function decided(row: TopicMerge, together: boolean): TopicMerge {
		const status = statusAfter(row, together);
		const moves = { suggested: 0, kept_apart: 0, merged: row.from_lessons, undone: row.lessons }[
			status
		];
		const over = { merged: moves, undone: -moves, suggested: 0, kept_apart: 0 }[status];
		return {
			...row,
			status,
			lessons: moves,
			decided_by: 'operator',
			decided_at: new Date().toISOString(),
			from_lessons: row.from_lessons - over,
			to_lessons: row.to_lessons + over
		};
	}

	/** Pair 3 is refused, pair 4 gets no answer, pair 5 is stored without one, pair 6 has no lessons to read. */
	async function answerAsMike(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
		const url = new URL(String(input), location.origin);
		const [, id, what] = /topic-merges\/(\d+)\/(\w+)$/.exec(url.pathname) ?? [];
		if (id === undefined) {
			const status = url.searchParams.get('status');
			return url.pathname.endsWith('/topic-merges')
				? json(stored.filter((row) => row.status === status))
				: json([]);
		}
		const row = stored.find((one) => one.id === Number(id))!;
		if (what === 'lessons') {
			return row.id === 6 ? json({ error: 'the lessons are locked' }, 503) : json(lessonsOf(row));
		}
		if (row.id === 3) return json({ error: REFUSED }, 503);
		if (row.id === 4) throw new TypeError('Failed to fetch');
		const { together } = JSON.parse(String(init?.body)) as { together: boolean };
		const now = decided(row, together);
		stored = stored.map((one) => (one.id === now.id ? now : one));
		if (row.id === 5) throw new TypeError('Failed to fetch');
		return json(now);
	}

	function beforeEach(): () => void {
		const real = globalThis.fetch;
		stored = PAIRS;
		globalThis.fetch = answerAsMike as typeof fetch;
		return () => {
			globalThis.fetch = real;
		};
	}

	const { Story } = defineMeta({
		title: 'Memory/TopicMergesSection',
		component: TopicMergesSection,
		tags: ['autodocs']
	});
</script>

<script lang="ts">
	let view = $state<TopicMergeView>('waiting');
	let merges = $state.raw<TopicMerge[] | null>(null);
	let failure = $state<string | null>('mike is starting');
</script>

<Story
	name="TopicMergesSection"
	{beforeEach}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const rowOf = (id: number) =>
			canvasElement.querySelector<HTMLElement>(`[data-merge-id="${id}"]`)!;
		const headerOf = (id: number) => within(rowOf(id)).getAllByRole('button')[0]!;
		const topOf = (id: number) => rowOf(id).getBoundingClientRect().top;
		const press = (id: number, name: string) =>
			userEvent.click(within(rowOf(id)).getByRole('button', { name }));
		// Svelte holds an opening row shut with an animation that has already finished, so any animation
		// left in the list, running or not, means a row still has to move.
		const settled = () =>
			waitFor(() =>
				expect(rowOf(1).closest('ul')!.getAnimations({ subtree: true })).toHaveLength(0)
			);

		await expect(canvas.getByRole('alert')).toHaveTextContent('Could not load the topics');
		await userEvent.click(canvas.getByRole('button', { name: 'Retry' }));
		await expect(canvas.getByRole('button', { name: 'Waiting 6' })).toHaveAttribute(
			'aria-pressed',
			'true'
		);
		await expect(canvas.getByRole('heading', { level: 2 })).toHaveTextContent(
			/^Topics that may be the same$/
		);
		await expect(canvas.getAllByRole('heading', { level: 3 })).toHaveLength(5);

		// Merged and taken back: the pair stays, the one below it does not move, the focus is on its header.
		await userEvent.click(headerOf(1));
		const firstLesson = await within(rowOf(1)).findByText(/^Lesson 1000 · convention/);
		await waitFor(() => expect(firstLesson).toBeVisible());
		await expect(within(rowOf(1)).getByRole('heading', { name: /kiln-firing · 2/ })).toBeVisible();
		await settled();
		const below = topOf(2);
		await press(1, 'Same topic');
		await waitFor(() => expect(headerOf(1)).toHaveFocus());
		const merged = 'Merged by hand. 2 lessons moved to kiln-firings.';
		await expect(within(rowOf(1)).getByTestId('topic-merge-decided')).toHaveTextContent(merged);
		await expect(canvas.getByText(merged, { selector: '[role="status"] *' })).toBeInTheDocument();
		await expect(headerOf(1)).toHaveTextContent('kiln-firing merged into kiln-firings');
		await expect(canvas.getByRole('button', { name: 'Waiting 5' })).toBeInTheDocument();
		for (const name of [
			'Moved from kiln-firing · 2 lessons',
			'Already in kiln-firings · 3 lessons'
		])
			await expect(within(rowOf(1)).getByRole('region', { name })).toBeVisible();
		await expect(topOf(2)).toBeCloseTo(below, 0);
		await press(1, 'Undo the merge');
		await expect(
			await within(rowOf(1)).findByText('Merge undone. 2 lessons went back to kiln-firing.')
		).toBeVisible();
		await expect(topOf(2)).toBeCloseTo(below, 0);
		await userEvent.click(headerOf(1));

		// One lesson against 74, under names of 45 characters.
		await userEvent.click(headerOf(2));
		const many = await within(rowOf(2)).findByRole('group', { name: /74 lessons/ });
		await expect(many.querySelectorAll('li')).toHaveLength(74);
		await waitFor(() => expect(many).toHaveAttribute('tabindex', '0'));
		await settled();
		const belowLong = topOf(3);
		await press(2, 'Different topics');
		await expect(await within(rowOf(2)).findByText('Kept apart. No lesson moved.')).toBeVisible();
		await expect(topOf(3)).toBeCloseTo(belowLong, 0);
		await press(2, 'Same topic');
		await expect(
			await within(rowOf(2)).findByText(`Merged by hand. 1 lesson moved to ${LONG_TO}.`)
		).toBeVisible();
		await expect(topOf(3)).toBeCloseTo(belowLong, 0);
		await userEvent.click(headerOf(2));

		// A refusal stands beside the pressed button in mike's own words, and moves nothing.
		await userEvent.click(headerOf(3));
		await within(rowOf(3)).findByText(/^Lesson 3000/);
		await settled();
		const belowRefused = topOf(4);
		await press(3, 'Same topic');
		await expect(await within(rowOf(3)).findByRole('alert')).toHaveTextContent(REFUSED);
		await expect(within(rowOf(3)).getByRole('button', { name: 'Same topic' })).toHaveFocus();
		await expect(topOf(4)).toBeCloseTo(belowRefused, 0);

		// No answer at all, and an answer that was lost after mike had stored the decision.
		await userEvent.click(headerOf(4));
		await press(4, 'Different topics');
		await expect(await within(rowOf(4)).findByRole('alert')).toHaveTextContent(
			new NoAnswerError('POST', '/api/lessons/topic-merges/4/decision').message
		);
		await userEvent.click(headerOf(5));
		await press(5, 'Different topics');
		const storedAnyway = await within(rowOf(5)).findByText('Kept apart. No lesson moved.');
		await waitFor(() => expect(storedAnyway).toBeVisible());

		await userEvent.click(
			canvas.getByRole('button', { name: 'Next page of Topics that may be the same' })
		);
		await userEvent.click(headerOf(6));
		await expect(await within(rowOf(6)).findByRole('alert')).toHaveTextContent(
			'the lessons are locked'
		);
		await waitFor(() =>
			expect(within(rowOf(6)).getByRole('button', { name: 'Same topic' })).toBeVisible()
		);

		// The answered pairs are in their own view once it is chosen, and an older merge can be undone there.
		await userEvent.click(canvas.getByRole('button', { name: 'Merged 2' }));
		await userEvent.click(headerOf(7));
		await expect(within(rowOf(7)).getByTestId('topic-merge-decided')).toHaveTextContent(
			/^Merged by mike on .+\. 2 lessons moved to price-lists\.$/
		);
		const moved = await within(rowOf(7)).findByRole('heading', {
			name: 'Moved from price-list · 2 lessons'
		});
		await waitFor(() => expect(moved).toBeVisible());
		await userEvent.click(canvas.getByRole('button', { name: 'Apart 4' }));
		await expect(canvas.getAllByRole('heading', { level: 3 })).toHaveLength(4);
		await userEvent.click(canvas.getByRole('button', { name: 'Waiting 3' }));
		await userEvent.click(headerOf(3));
	}}
>
	{#snippet template()}
		<div class="bg-[var(--surface-bg)] p-4">
			<TopicMergesSection
				{merges}
				{failure}
				{view}
				onRetry={() => {
					failure = null;
					merges = PAIRS;
				}}
				onView={(next) => {
					view = next;
				}}
			/>
		</div>
	{/snippet}
</Story>
