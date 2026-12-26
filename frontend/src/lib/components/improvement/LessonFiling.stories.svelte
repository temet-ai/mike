<!--
The two filing bands in frames as wide as the page gives them: a lesson that can be filed, one for a
single stage role, an archived one, and one that was rejected on the page. The first is refused, gets no
answer, and is then saved.
-->
<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import { NoAnswerError } from '$lib/api/decisions';
	import type { LessonFiledAs } from '$lib/api/improvement';
	import type { LessonChange, LessonFiling as Filing } from '$lib/api/lessonFiling';
	import LessonFiling from './LessonFiling.svelte';

	const REFUSED = '`topic` must name an area of work';

	function change(id: number, over: Partial<LessonChange>): LessonChange {
		return {
			id,
			field: 'topic',
			old_value: null,
			new_value: 'glaze-tests',
			lesson_revision: id,
			cause: 'topic_assign',
			attempt_id: null,
			changed_at: new Date(Date.UTC(2026, 11, id, 9, 30)).toISOString(),
			...over
		};
	}

	const HISTORY: LessonChange[] = [
		change(1, { new_value: 'glaze-test' }),
		change(2, { field: 'text', new_value: 'Test a new glaze on three tiles.', cause: 'operator' }),
		change(3, { field: 'placement', old_value: 'none', new_value: 'skill', cause: null }),
		change(4, { old_value: 'glaze-test', cause: 'topic_merge' })
	];

	let changes: LessonChange[] = [];
	let sent: Filing[] = [];

	function json(body: unknown, status = 200): Response {
		return new Response(JSON.stringify(body), {
			status,
			headers: { 'content-type': 'application/json' }
		});
	}

	/** Refuses an empty topic, does not answer for "lost", and stores the rest as mike does. */
	async function answerAsMike(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
		const url = String(input);
		if (url.endsWith('/changes')) {
			if (url.includes('/3/')) return json({ error: 'the changes are locked' }, 503);
			return json(url.includes('/1/') ? changes : []);
		}
		if (!url.endsWith('/filing')) return json([]);
		const filing = JSON.parse(String(init?.body)) as Filing;
		sent.push(filing);
		if (filing.topic === '') return json({ error: REFUSED }, 400);
		if (filing.topic === 'lost') throw new TypeError('Failed to fetch');
		const topic = filing.topic?.toLowerCase().replaceAll(' ', '-') ?? null;
		const audience = filing.audience ?? null;
		const next = changes.length + 1;
		if (topic !== null) {
			const over = { old_value: 'glaze-tests', new_value: topic, cause: 'operator' };
			changes = [...changes, change(next, over)];
		}
		if (audience !== null) {
			const over = { field: 'audience', new_value: audience, cause: 'operator' } as const;
			changes = [...changes, change(next + 1, over)];
		}
		return json({ id: 1, topic, audience });
	}

	function beforeEach(): () => void {
		const real = globalThis.fetch;
		changes = HISTORY;
		sent = [];
		globalThis.fetch = answerAsMike as typeof fetch;
		return () => {
			globalThis.fetch = real;
		};
	}

	interface Case {
		id: number;
		name: string;
		filing: LessonFiledAs;
		archived?: boolean;
		justRejected?: boolean;
	}

	const CASES: Case[] = [
		{ id: 1, name: 'Open', filing: { topic: 'glaze-tests', audience: null, role: null } },
		{
			id: 2,
			name: 'One role',
			filing: { topic: null, audience: 'stage_role', role: 'reviewer' }
		},
		{
			id: 3,
			name: 'Archived',
			filing: { topic: 'kiln-firings', audience: 'any', role: null },
			archived: true
		},
		{
			id: 4,
			name: 'Rejected here',
			filing: {
				topic: 'drying-racks-and-shelves-in-the-back-workshop',
				audience: 'operator',
				role: null
			},
			justRejected: true
		}
	];

	const { Story } = defineMeta({
		title: 'Improvement/LessonFiling',
		component: LessonFiling,
		tags: ['autodocs'],
		// Four lessons side by side repeat the names of the two bands. A page has one lesson.
		parameters: { a11y: { config: { rules: [{ id: 'landmark-unique', enabled: false }] } } }
	});
</script>

<Story
	name="LessonFiling"
	{beforeEach}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const frame = (name: string) => within(canvas.getByRole('complementary', { name }));
		const open = frame('Open');
		const topic = open.getByRole('textbox', { name: 'Topic' });
		const saveButton = open.getByRole('button', { name: 'Save' });
		const answer = saveButton.parentElement!.querySelector('[role="status"]')!;
		const band = open.getByRole('heading', { name: 'Changes to its filing' });

		await expect(saveButton).toHaveAttribute('aria-disabled', 'true');
		await expect(open.getByText('not decided yet')).toBeVisible();
		await expect(await open.findByText('two topics were merged')).toHaveAttribute(
			'href',
			expect.stringMatching(/\/memory\?topics=merged#topics$/)
		);
		await expect(open.getByText('Placement')).toBeVisible();
		await expect(open.queryByText(/three tiles/)).toBeNull();
		const bandTop = band.getBoundingClientRect().top;

		// Refused: the sentence as it came, what was typed stays, and Enter keeps the focus in the box.
		await userEvent.clear(topic);
		await userEvent.keyboard('{Enter}');
		await waitFor(() => expect(answer).toHaveTextContent(REFUSED));
		await expect(topic).toHaveValue('');
		await waitFor(() => expect(topic).toHaveFocus());
		await expect(band.getBoundingClientRect().top).toBeCloseTo(bandTop, 0);

		await userEvent.type(topic, 'lost');
		await expect(answer.textContent?.trim()).toBe('');
		await userEvent.click(saveButton);
		await waitFor(() =>
			expect(answer).toHaveTextContent(new NoAnswerError('POST', '/api/lessons/1/filing').message)
		);
		await expect(topic).toHaveValue('lost');
		await expect(band.getBoundingClientRect().top).toBeCloseTo(bandTop, 0);

		// Saved: only what differs is sent, and the topic comes back as mike writes it.
		await userEvent.clear(topic);
		await userEvent.type(topic, 'Glaze Recipes');
		await userEvent.click(open.getByRole('radio', { name: /Every session/ }));
		await userEvent.click(saveButton);
		await waitFor(() => expect(answer).toHaveTextContent('Saved as glaze-recipes.'));
		await expect(topic).toHaveValue('glaze-recipes');
		await expect(saveButton).toHaveFocus();
		await expect(open.queryByText('not decided yet')).toBeNull();
		await waitFor(() => expect(open.getAllByText(/filed by hand/)).toHaveLength(2));
		await expect(sent.at(-1)).toEqual({ topic: 'Glaze Recipes', audience: 'any' });
		await expect(band.getBoundingClientRect().top).toBeCloseTo(bandTop, 0);

		const role = frame('One role');
		await expect(role.getByText(/^Only sessions with the role reviewer\./)).toBeVisible();
		await expect(role.queryByRole('radio')).toBeNull();
		await expect(role.getByRole('textbox', { name: 'Topic' })).toBeEnabled();
		await expect(await role.findByText('Its filing has not changed.')).toBeVisible();

		const archived = frame('Archived');
		await expect(archived.getByText('An archived lesson cannot be filed.')).toBeVisible();
		await expect(archived.getByText('Who gets it')).toBeVisible();
		await expect(archived.getByText('every session')).toBeVisible();
		await expect(archived.queryByRole('textbox')).toBeNull();
		await expect(await archived.findByRole('alert')).toHaveTextContent('the changes are locked');

		const rejected = frame('Rejected here');
		await expect(rejected.getByRole('textbox', { name: 'Topic' })).toBeDisabled();
		await expect(rejected.getByText(/^The lesson is archived now/)).toBeVisible();
	}}
>
	{#snippet template()}
		<div class="flex flex-wrap items-start gap-4 bg-[var(--surface-bg)] p-4">
			{#each CASES as one (one.id)}
				<aside class="edge mech-group w-full" aria-label={one.name}>
					<LessonFiling
						lessonId={one.id}
						filing={one.filing}
						archived={one.archived ?? false}
						justRejected={one.justRejected}
					/>
				</aside>
			{/each}
		</div>
	{/snippet}
</Story>
