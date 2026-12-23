<script lang="ts">
	import Badge from '$lib/components/shared/Badge.svelte';
	import TitleHint from '$lib/components/shared/TitleHint.svelte';
	import { FEATURE_COPY } from '$lib/settings/featureCopy';
	import { formatClockAbsolute } from '$lib/time';
	import type { DeliveryToggle, SessionDelivery, SettingBasis } from '$lib/api/sessionDelivery';
	import { projectNames } from '$lib/projectNames.svelte';

	interface Props {
		data: SessionDelivery;
	}

	let { data }: Props = $props();

	const profile = $derived(data.profile);
	const models = $derived([...profile.models].sort((a, b) => b.request_count - a.request_count));

	const BASIS_LABEL: Record<SettingBasis, string> = {
		session_frozen: 'frozen when the session started',
		change_log_at_session_start: 'from the change log at session start',
		current_settings: 'current settings'
	};

	const FEATURES_HINT =
		'Each feature is read as it stood when the session started: either frozen with the session, or taken from the settings change log at that time. Only features that were not on are listed.';

	function plural(n: number, word: string): string {
		return `${n} ${word}${n === 1 ? '' : 's'}`;
	}

	function featureLabel(key: string): string {
		return FEATURE_COPY[key]?.label ?? key.replaceAll('_', ' ');
	}

	function stateLabel(toggle: DeliveryToggle): string {
		if (toggle.enabled === null) return 'unknown';
		return toggle.enabled ? 'on' : 'off';
	}

	const onCount = $derived(profile.toggles.filter((t) => t.enabled === true).length);
	const differing = $derived(
		profile.toggles.filter((t) => t.enabled !== true || t.changed_since_session_start)
	);
	const featuresHeading = $derived(
		onCount === profile.toggles.length
			? `Features · all ${profile.toggles.length} on`
			: `Features · ${onCount} of ${profile.toggles.length} on`
	);
	const project = $derived({
		project_path: profile.project.path,
		display_name: profile.project.name
	});
	const place = $derived(projectNames.place(project));
</script>

<div class="sdp" data-slot="session-delivery-profile">
	<h4 class="sdp-heading">Effective profile</h4>
	<dl class="sdp-facts">
		<dt>Project</dt>
		<dd>
			{projectNames.name(project)}
			<span class="sdp-dim">
				{place === null ? '' : `${place} · `}resolved by {profile.project.resolution}
			</span>
		</dd>
		<dt>Seen</dt>
		<dd>{formatClockAbsolute(profile.first_seen)} to {formatClockAbsolute(profile.last_seen)}</dd>
		<dt>Models</dt>
		<dd>
			{#each models as model (model.model ?? 'none')}
				<span class="sdp-model">
					{(model.model ?? 'unknown model').toLowerCase()}
					<span class="sdp-dim">{plural(model.request_count, 'request')}</span>
				</span>
			{:else}
				<span class="sdp-dim">no requests captured</span>
			{/each}
		</dd>
		<dt>Agents</dt>
		<dd>
			{#each profile.agents as agent, index (index)}
				<Badge variant="tag-blue">{agent.persona ?? agent.agent_name ?? 'agent'}</Badge>
			{:else}
				<span class="sdp-dim">main session only</span>
			{/each}
		</dd>
		<dt>Lesson limits</dt>
		<dd>
			{profile.limits.inject_lessons ? 'lessons on' : 'lessons off'}, up to
			{profile.limits.max_lessons_to_inject} per reminder and
			{profile.limits.max_lessons_per_topic} per recalled topic
		</dd>
	</dl>

	<h4 class="sdp-heading">
		{featuresHeading}
		<TitleHint text={FEATURES_HINT} title="Features" />
	</h4>
	{#if differing.length > 0}
		<ul class="sdp-toggles" role="list" aria-label="Features that were not on for this session">
			{#each differing as toggle (toggle.key)}
				<li class="sdp-toggle" data-slot="session-delivery-toggle" data-key={toggle.key}>
					<span class="sdp-toggle__key">{featureLabel(toggle.key)}</span>
					<Badge variant={toggle.enabled === null ? 'chip-warning' : 'chip-muted'}>
						{stateLabel(toggle)}
					</Badge>
					{#if toggle.changed_since_session_start}
						<Badge variant="chip-warning">
							changed since, now {toggle.enabled_now ? 'on' : 'off'}
						</Badge>
					{/if}
					<span class="sdp-dim">{BASIS_LABEL[toggle.basis]}</span>
				</li>
			{/each}
		</ul>
	{/if}

	{#if profile.toggle_changes.length > 0}
		<h4 class="sdp-heading">Toggle changes since the session started</h4>
		<ul class="sdp-changes" role="list">
			{#each profile.toggle_changes as change (change.key + change.changed_at)}
				<li>
					<span class="sdp-toggle__key">{featureLabel(change.key)}</span>
					{change.enabled_before === null ? 'created' : change.enabled_before ? 'on' : 'off'}
					to {change.enabled_after === null ? 'removed' : change.enabled_after ? 'on' : 'off'}
					<span class="sdp-dim">
						{formatClockAbsolute(change.changed_at)} via {change.via} · {change.during_session
							? 'while the session was running'
							: 'after the session'}
					</span>
				</li>
			{/each}
		</ul>
	{/if}
</div>

<style>
	.sdp {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.sdp-heading {
		margin: 0;
		font-family: var(--font-mono, monospace);
		display: flex;
		align-items: center;
		gap: var(--space-2);
		font-size: var(--text-xs);
		font-weight: var(--weight-display);
		text-transform: uppercase;
		letter-spacing: var(--track-display);
		color: var(--text-2);
	}
	.sdp-facts {
		display: grid;
		grid-template-columns: max-content 1fr;
		gap: var(--space-1) var(--space-3);
		margin: 0;
		font-size: var(--text-sm);
		color: var(--text-1);
	}
	.sdp-facts dt {
		color: var(--text-2);
	}
	.sdp-facts dd {
		margin: 0;
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1);
		align-items: center;
	}
	.sdp-dim {
		font-size: var(--text-xs);
		color: var(--text-3);
	}
	.sdp-model {
		font-family: var(--font-mono, monospace);
		margin-right: var(--space-3);
	}
	.sdp-toggles,
	.sdp-changes {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		margin: 0;
		padding: 0;
		list-style: none;
		font-size: var(--text-sm);
	}
	.sdp-toggle {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.sdp-toggle__key {
		color: var(--text-1);
	}
</style>
