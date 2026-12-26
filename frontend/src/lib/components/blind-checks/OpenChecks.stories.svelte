<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import { KEY, openChecksFixture } from './__fixtures__/blindChecks';
	import OpenChecks from './OpenChecks.svelte';

	const { Story } = defineMeta({
		title: 'Blind checks/OpenChecks',
		component: OpenChecks,
		tags: ['autodocs']
	});
	const checks = openChecksFixture().map((check, i) =>
		i === 1 ? { ...check, label: null, session: { ...check.session, project: null } } : check
	);
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const links = canvas.getAllByRole('link');
		await expect(links.map((link) => link.getAttribute('aria-label'))).toEqual([
			'Blind check 14',
			'Blind check 11'
		]);
		await expect(links[0]).toHaveAttribute('href', `/decisions/check/${KEY}`);
		await expect(canvas.getByText('Name of session_judge')).toBeVisible();
		await expect(canvas.getAllByText('ledger')).toHaveLength(1);
		// The link covers its row: the far cell is under it.
		const cell = canvas.getAllByRole('cell')[4] as HTMLElement;
		const box = cell.getBoundingClientRect();
		const hit = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
		await expect(hit).toBe(links[0]);
	}}
>
	{#snippet template()}
		<div class="w-[1138px] bg-[var(--surface-card)]">
			<OpenChecks {checks} labelOf={(point) => `Name of ${point}`} />
		</div>
	{/snippet}
</Story>
