<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, within } from 'storybook/test';
	import OutcomesSection from './OutcomesSection.svelte';
	import { OUTCOMES_PER_PAGE } from './listPages';
	import type { LessonOutcomeSummary } from '$lib/api/memoryFeedback';

	const OUTCOMES: LessonOutcomeSummary[] = Array.from({ length: 23 }, (_, i) => ({
		lesson_id: i + 1,
		kind: 'long_term',
		lesson_text: `Run the tests of the crates you changed, lesson ${i + 1}.`,
		injection_count: 14,
		distinct_session_count: 9,
		outcomes_observed_after_injection: [
			{ outcome: 'success', count: 6, avg_quality_score: 0.82 },
			{ outcome: 'failure', count: 1, avg_quality_score: 0.12 }
		]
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
		await userEvent.click(next);
		seen.push(...shownIds());
		await userEvent.click(next);
		await expect(shownIds()).toEqual([21, 22, 23]);
		seen.push(...shownIds());
		await expect(seen).toEqual(OUTCOMES.map((outcome) => outcome.lesson_id));
		await expect(next).toHaveAttribute('aria-disabled', 'true');
	}}
/>
