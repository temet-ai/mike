<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { within, expect } from 'storybook/test';
	import ScopedWorkTable from './ScopedWorkTable.svelte';
	import { ACTOR_WORK, actorWork } from '$lib/test-support/actorWorkFixtures';

	const { Story } = defineMeta({
		title: 'Routes/Settings/Detail/ScopedWorkTable',
		component: ScopedWorkTable
	});

	const EVERY_PROBLEM = [
		actorWork('turn_judge', {
			ready: 12,
			oldest_ready_secs: 2_400,
			problems: ['ready_not_taken']
		}),
		actorWork('lesson_proposer', {
			refused: 131,
			oldest_held_secs: 324_000,
			problems: ['held_too_long']
		}),
		actorWork('steering_intake', { failed: 1, most_attempts: 8, problems: ['keeps_failing'] }),
		actorWork('fleet_steerer', {
			calls: 1_049,
			repeated_calls: 246,
			problems: ['repeats_calls']
		}),
		actorWork('supply_verdict', { problems: ['stores_nothing'] })
	];
</script>

{#snippet framed(args: { work?: typeof ACTOR_WORK })}
	<!-- The width the settings page gives the table at 1440. -->
	<div style="width:838px; background:var(--surface-bg);">
		<ScopedWorkTable work={args.work ?? []} />
	</div>
{/snippet}

<Story name="Every actor" args={{ work: ACTOR_WORK }} template={framed} />

<Story
	name="Every kind of problem"
	args={{ work: EVERY_PROBLEM }}
	template={framed}
	play={async ({ canvasElement }) => {
		const table = within(canvasElement).getByRole('table', { name: 'Work per session' });
		for (const words of [
			'ready for 40 min and not taken',
			'refused or waiting for 4 d',
			'failed 8 times',
			'asks the same again',
			'stores nothing'
		]) {
			await expect(within(table).getByText(words)).toBeVisible();
		}
	}}
/>
