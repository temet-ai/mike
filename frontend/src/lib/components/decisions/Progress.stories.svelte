<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, within } from 'storybook/test';
	import { NOW } from '$lib/decisions/__fixtures__/points';
	import { PROGRESS_POINTS } from '$lib/decisions/__fixtures__/progress';
	import Progress from './Progress.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/Progress',
		component: Progress,
		tags: ['autodocs'],
		// Every point here has a part called Progress; a page has one.
		parameters: { a11y: { config: { rules: [{ id: 'landmark-unique', enabled: false }] } } }
	});
	const points = Object.values(PROGRESS_POINTS).map((of) => of());
	const onOpenFit = fn();

	const mail = PROGRESS_POINTS.mail_reply_link();
	const [newest] = mail.fits ?? [];
	const at = new Date(NOW - 3_600_000).toISOString();
	const second = newest
		? [{ ...newest, key: 'second', id: 900, decision: 'insufficient' as const, at }]
		: [];
	let refreshed = $state(false);
	const refreshing = $derived(
		refreshed ? { ...mail, fits: [...second, ...(mail.fits ?? [])] } : mail
	);
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const of = (point: string) => {
			const found = canvasElement.querySelector<HTMLElement>(`[data-point="${point}"]`);
			if (!found) throw new Error(`No ${point}`);
			return found;
		};
		const words = (point: string) => of(point).textContent?.replace(/\s+/g, ' ') ?? '';

		await expect(words('recall_topic')).toContain('0 cases to learn from, 14 only for testing.');
		await expect(words('recall_topic')).toContain(
			'Cases can come from blind_check (you), blind_check_hard (you) and turn_receipts (rule).'
		);
		await expect(words('topic_merge')).toContain('No source of this point may train a model.');
		await expect(words('change_author')).toContain('14 cases to learn from');
		await expect(words('supply_verdict')).toContain('7 questions');
		await expect(words('project_merge')).toContain('No curve was recorded for this fit.');
		// A mike that sends no curves gets one line for all its questions, not a dash for each.
		await expect(words('fleet_triage')).not.toContain('—');
		await expect(
			words('fleet_triage').match(/Learning curves need a newer version of mike\./g)
		).toHaveLength(1);
		await expect(words('project_merge')).toContain('On trial answers nothing yet');
		await expect(words('weasel_after')).toContain(
			"Can't be used: it was changed after it was stored"
		);
		await expect(words('weasel_after')).not.toMatch(/chosen/i);
		await expect(of('weasel_after').querySelector('[data-part="wash"]')).toBeNull();
		for (const point of ['recall_topic', 'topic_merge', 'change_author', 'supply_verdict'])
			await expect(of(point).querySelector('[data-slot="progress-fits"] svg')).toBeNull();

		// A question with too few cases is never written of as a model.
		for (const group of canvasElement.querySelectorAll('[data-group="few"]'))
			await expect(group.textContent).not.toMatch(/chosen|learning curve|figure/i);

		// A fit that comes with a refresh moves nothing, also where it is the second of its question.
		const late = canvasElement.querySelector<HTMLElement>('[data-refresh]')!;
		const below = () => late.getBoundingClientRect().height;
		const height = below();
		await userEvent.click(within(canvasElement).getByRole('button', { name: 'Refresh' }));
		await expect(
			within(late)
				.getByRole('group', { name: /^Fits of which/ })
				.querySelectorAll('button')
		).toHaveLength(2);
		await expect(below()).toBe(height);

		// Choosing a fit changes its own question and moves nothing.
		const judge = of('turn_judge');
		const question = (axis: string) =>
			judge.querySelector<HTMLElement>(`[data-question="turn_judge_v4/${axis}"]`)!;
		const others = () =>
			[...judge.querySelectorAll<HTMLElement>('[data-question]')]
				.filter((row) => row !== question('check_happened'))
				.map((row) => row.textContent);
		const top = (element: Element) => element.getBoundingClientRect().top;
		const places = () =>
			[...judge.querySelectorAll('[data-question]')].map((row) => top(row) - top(judge));
		const [before, at] = [others(), places()];
		await userEvent.click(
			within(question('check_happened')).getByRole('button', { name: /^2 December, too few/ })
		);
		await expect(question('check_happened').textContent).toContain(
			'No curve was recorded for this fit.'
		);
		await expect(others()).toEqual(before);
		await expect(places()).toEqual(at);

		// This preview has both a heading and a reason for two missing steps.
		const reaction = question('reaction');
		await userEvent.click(within(reaction).getByRole('button', { name: /, too few cases/ }));
		await expect(reaction.textContent).toContain('Preview, no model made');
		await expect(reaction.textContent).toContain('25%, 50%: nothing can be learned');
		await expect(places()).toEqual(at);

		await userEvent.click(within(question('done')).getByRole('button', { name: /^21 Dec / }));
		await expect(onOpenFit).toHaveBeenCalledTimes(1);
	}}
>
	{#snippet template()}
		<div class="flex w-[1172px] flex-col gap-4 bg-[var(--surface-bg)] p-4">
			{#each points as point (point.point)}
				<div class="edge mech-group" data-point={point.point}>
					<Progress {point} now={NOW} {onOpenFit} />
				</div>
			{/each}
			<div class="edge mech-group" data-refresh>
				<Progress point={refreshing} now={NOW} {onOpenFit} />
			</div>
			<button type="button" class="self-start" onclick={() => (refreshed = true)}>Refresh</button>
		</div>
	{/snippet}
</Story>
