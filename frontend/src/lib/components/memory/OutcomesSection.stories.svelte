<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, within } from 'storybook/test';
	import OutcomesSection from './OutcomesSection.svelte';
	import { OUTCOMES_PER_PAGE } from './listPages';
	import type { LessonOutcomeSummary } from '$lib/api/memoryFeedback';

	const OUTCOMES: LessonOutcomeSummary[] = Array.from({ length: 23 }, (_, i) => ({
		lesson_id: i + 1,
		lesson_text: `Run \`scripts/cx nextest run\` for the crates you changed, lesson ${i + 1}.`,
		injection_count: 14,
		distinct_session_count: 9,
		// Nothing was judged after the second one.
		outcome_counts:
			i === 1
				? { success: 0, partial: 0, failure: 0, unknown: 0 }
				: { success: 6, partial: 0, failure: 1, unknown: 0 },
		mean_quality_score: i === 1 ? null : 0.7234
	}));

	const { Story } = defineMeta({
		title: 'Memory/OutcomesSection',
		component: OutcomesSection,
		tags: ['autodocs']
	});
</script>

<Story
	name="OutcomesSection"
	args={{ outcomes: OUTCOMES }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const shownIds = () =>
			[...canvasElement.querySelectorAll('[data-lesson-id]')].map((row) =>
				Number(row.getAttribute('data-lesson-id'))
			);
		const next = canvas.getByRole('button', { name: 'Next page of Outcomes' });

		await expect(canvas.getByRole('heading', { level: 2 })).toHaveTextContent('Outcomes · 23');
		const seen = shownIds();
		await expect(seen).toHaveLength(OUTCOMES_PER_PAGE);

		const texts = [...canvasElement.querySelectorAll('[data-lesson-id] p[data-lesson-text]')];
		await expect(texts).toHaveLength(OUTCOMES_PER_PAGE);
		for (const text of texts) {
			await expect(text.querySelector('code')).toHaveTextContent('scripts/cx nextest run');
			await expect(text).not.toHaveTextContent('`');
		}
		const row = (id: number) => canvasElement.querySelector(`[data-lesson-id="${id}"]`)!;
		for (const chip of canvasElement.querySelectorAll('[data-lesson-id] span')) {
			await expect(chip).not.toBeEmptyDOMElement();
		}
		await expect(
			[...row(1).querySelectorAll('span')].map((chip) =>
				chip.textContent?.replace(/\s+/g, ' ').trim()
			)
		).toEqual([
			'lesson #1',
			'injected 14×',
			'9 distinct sessions',
			'success 6',
			'failure 1',
			'average quality 0.72'
		]);
		await expect(row(2)).toHaveTextContent('No session has been judged since it was injected.');

		await userEvent.click(next);
		seen.push(...shownIds());
		await userEvent.click(next);
		await expect(shownIds()).toEqual([21, 22, 23]);
		seen.push(...shownIds());
		await expect(seen).toEqual(OUTCOMES.map((outcome) => outcome.lesson_id));
		await expect(next).toHaveAttribute('aria-disabled', 'true');
	}}
/>
