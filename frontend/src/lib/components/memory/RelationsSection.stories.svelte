<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, within } from 'storybook/test';
	import { clockFrom } from '$lib/test-support/storyClock';
	import RelationsSection from './RelationsSection.svelte';
	import { RELATIONS_PER_PAGE } from './listPages';
	import type { LessonRelation, RightKind } from '$lib/api/memoryFeedback';
	import { confirmedResult, rejectedResult } from './relationWords';

	function relation(n: number, over: Partial<LessonRelation> = {}): LessonRelation {
		return {
			id: n,
			uuid: `018f7c00-0000-7000-8000-${String(n).padStart(12, '0')}`,
			kind: 'refines',
			status: 'proposed',
			method: 'adjudicated',
			from_lesson_id: 100 + n,
			from_lesson_text: `Build with the shared \`CARGO_TARGET_DIR\`; relation ${n}.`,
			from_lesson_created_at: '2026-07-24T11:00:00Z',
			to_lesson_id: 200 + n,
			to_lesson_text: `Install \`lld\` first; relation ${n}.`,
			to_lesson_created_at: '2026-06-17T08:00:00Z',
			candidate_distance: 0.0421,
			evidence_json: {},
			proposer_model: 'claude-sonnet-5',
			proposer_rationale: 'Both name the step before `make spa`.',
			adjudicator_model: null,
			adjudicator_agrees: null,
			adjudicator_rationale: null,
			detector_version: 'lesson-relations-v1',
			proposed_at: '2026-07-29T02:10:00Z',
			decided_at: null,
			decided_by: null,
			created_at: '2026-07-29T02:10:00Z',
			...over
		};
	}

	const REFUSED = 'relation 3 was already decided';
	const top = (card: Element): number => card.getBoundingClientRect().top;

	const { Story } = defineMeta({
		title: 'Memory/RelationsSection',
		component: RelationsSection,
		tags: ['autodocs'],
		beforeEach: clockFrom('2026-07-29T14:00:00Z')
	});
</script>

<script lang="ts">
	import { SvelteMap } from 'svelte/reactivity';

	let page = $state(1);
	let relations = $state(Array.from({ length: 12 }, (_, i) => relation(i + 1)));
	const shown = $derived(
		relations.slice((page - 1) * RELATIONS_PER_PAGE, page * RELATIONS_PER_PAGE)
	);

	const results = new SvelteMap<number, string>();
	let decideErrors = $state<Record<number, string>>({});

	function decide(id: number, status: 'confirmed' | 'rejected', result: string): void {
		const decided = { status, decided_at: new Date().toISOString() };
		relations = relations.map((r) => (r.id === id ? { ...r, ...decided } : r));
		results.set(id, result);
	}
	function confirm(relation: LessonRelation): void {
		decide(relation.id, 'confirmed', confirmedResult(relation));
	}
	/** The third relation is refused, the others are taken. */
	function reject(relation: LessonRelation, rightKind?: RightKind): void {
		if (relation.id === 3) decideErrors = { 3: REFUSED };
		else decide(relation.id, 'rejected', rejectedResult(relation, rightKind));
	}
</script>

<Story
	name="RelationsSection"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const shownIds = () =>
			[...canvasElement.querySelectorAll('[data-relation-id]')].map((card) =>
				Number(card.getAttribute('data-relation-id'))
			);
		const next = canvas.getByRole('button', { name: 'Next page of Relationships' });

		await expect(canvas.getByRole('heading', { level: 2 })).toHaveTextContent('Relationships · 12');
		const seen = shownIds();
		await expect(seen).toHaveLength(RELATIONS_PER_PAGE);
		const texts = [...canvasElement.querySelectorAll('[data-lesson-text]')];
		await expect(texts).toHaveLength(2 * RELATIONS_PER_PAGE);
		const rationales = canvas.getAllByText('make spa', { selector: 'code' });
		await expect(rationales).toHaveLength(RELATIONS_PER_PAGE);
		await expect(rationales[0]!.parentElement).not.toHaveTextContent('`');
		for (const text of texts) {
			await expect(text.querySelector('code')).toHaveTextContent(/^(CARGO_TARGET_DIR|lld)$/);
			await expect(text).not.toHaveTextContent('`');
		}
		await userEvent.click(canvas.getAllByRole('button', { name: 'Confirm' })[0]!);
		await expect(canvas.getByText('confirmed')).toBeInTheDocument();
		await expect(canvas.getByText('Confirmed. Nothing else changes.')).toBeInTheDocument();

		const cards = canvas.getAllByRole('article');
		const tops = cards.map(top);
		const second = within(cards[1]!);
		await expect(second.getByText('Lesson 202 · 17 Jun')).toBeInTheDocument();
		const reasons = second.getByRole('group', { name: 'Reject, because lesson 102' });
		await expect(within(reasons).getAllByRole('button')).toHaveLength(4);
		await userEvent.click(within(reasons).getByRole('button', { name: 'says the same again' }));
		await expect(
			second.getByText(
				'Rejected, because lesson 102 says the same as lesson 202. No new relation is made.'
			)
		).toBeInTheDocument();
		await expect(second.queryByRole('button', { name: 'Reject' })).not.toBeInTheDocument();
		await expect(cards[1]).toHaveFocus();

		const third = within(cards[2]!);
		await userEvent.click(third.getByRole('button', { name: 'is unrelated' }));
		await expect(third.getByRole('alert')).toHaveTextContent(REFUSED);
		const picked = third.getByRole('button', { name: /^is unrelated\s?, chosen$/ });
		await expect(picked).toHaveFocus();
		await expect(getComputedStyle(picked).textTransform).toBe('none');
		await expect(cards.map(top)).toEqual(tops);

		await userEvent.click(next);
		seen.push(...shownIds());
		await userEvent.click(next);
		await expect(shownIds()).toEqual([11, 12]);
		seen.push(...shownIds());
		await expect(seen).toEqual(Array.from({ length: 12 }, (_, i) => i + 1));
		await expect(next).toHaveAttribute('aria-disabled', 'true');
	}}
>
	{#snippet template()}
		<div class="bg-[var(--surface-bg)] p-4">
			<RelationsSection
				relations={shown}
				total={relations.length}
				{page}
				onPage={(next) => {
					page = next;
				}}
				onConfirm={confirm}
				onReject={reject}
				{results}
				{decideErrors}
			/>
		</div>
	{/snippet}
</Story>
