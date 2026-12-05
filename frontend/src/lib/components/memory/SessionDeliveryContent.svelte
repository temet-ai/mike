<script lang="ts">
	import Badge from '$lib/components/shared/Badge.svelte';
	import DeliveryRequestLink from '$lib/components/memory/DeliveryRequestLink.svelte';
	import { formatRelative } from '$lib/time';
	import type { DeliveryTopic, SessionDelivery, TopicState } from '$lib/api/sessionDelivery';

	interface Props {
		sessionId: string;
		data: SessionDelivery;
	}

	let { sessionId, data }: Props = $props();

	const TOPIC_LABEL: Record<TopicState, string> = {
		recalled: 'recalled on request',
		delivered_in_full: 'delivered as full lessons',
		available: 'available'
	};

	const deliveredTopics = $derived(data.topics.filter((t) => t.state !== 'available'));
	const undeliveredTopics = $derived(data.topics.filter((t) => t.state === 'available'));

	// When every delivered topic shares one state, the heading names it once and rows carry no tag.
	const commonState = $derived.by(() => {
		const first = deliveredTopics[0];
		return first && deliveredTopics.every((t) => t.state === first.state) ? first.state : null;
	});
	const DELIVERED_HEADING: Record<TopicState, string> = {
		recalled: 'Topics recalled on request',
		delivered_in_full: 'Topics delivered as full lessons',
		available: 'Topics delivered'
	};

	// What every lesson shares goes in the heading; rows mark only the ones that differ.
	const allOnce = $derived(data.lessons.every((l) => l.injection_count === 1));
	const commonLane = $derived.by(() => {
		const first = data.lessons[0]?.lanes.join(', ');
		return first && data.lessons.every((l) => l.lanes.join(', ') === first) ? first : null;
	});
	const lessonsHeading = $derived(
		[
			`Lessons delivered (${data.lessons.length})`,
			allOnce ? 'full text, once each' : 'full text',
			commonLane ?? ''
		]
			.filter(Boolean)
			.join(' · ')
	);

	function plural(n: number, word: string): string {
		return `${n} ${word}${n === 1 ? '' : 's'}`;
	}

	function availableText(topic: DeliveryTopic): string {
		const parts: string[] = [];
		if (topic.available_project_lessons > 0)
			parts.push(`${plural(topic.available_project_lessons, 'project lesson')}`);
		if (topic.available_shared_lessons > 0)
			parts.push(`${plural(topic.available_shared_lessons, 'shared lesson')}`);
		return parts.length > 0 ? `${parts.join(' and ')} available now` : 'no lessons available now';
	}

	function topicVariant(topic: DeliveryTopic): 'chip-active' | 'tag-blue' | 'chip-muted' {
		if (topic.state === 'recalled') return 'chip-active';
		if (topic.state === 'delivered_in_full') return 'tag-blue';
		return 'chip-muted';
	}
</script>

<div class="sdc" data-slot="session-delivery-content">
	{#if data.lessons.length > 0}
		<section class="sdc-section" aria-label="Lessons delivered">
			<h4 class="sdc-heading">{lessonsHeading}</h4>
			<ul class="sdc-list sdc-list--lines" role="list">
				{#each data.lessons as lesson (lesson.lesson_id)}
					<li class="sdc-line" data-slot="session-delivery-lesson">
						<span class="sdc-name">#{lesson.lesson_id}</span>
						<span class="sdc-dim">{lesson.kind}</span>
						{#if lesson.topic}<span class="sdc-dim">{lesson.topic}</span>{/if}
						{#if !allOnce}<span class="sdc-dim">{lesson.injection_count}×</span>{/if}
						{#if !commonLane && lesson.lanes.length > 0}
							<span class="sdc-dim">{lesson.lanes.join(', ')}</span>
						{/if}
						{#if lesson.personas.length > 0}
							<span class="sdc-dim">{lesson.personas.join(', ')}</span>
						{/if}
						{#if lesson.archived_at}
							<span class="sdc-dim">
								archived{lesson.archived_reason ? `: ${lesson.archived_reason}` : ''}
							</span>
						{/if}
						<DeliveryRequestLink
							{sessionId}
							requestId={lesson.first_request_id}
							label={`request #${lesson.first_request_id}`}
						/>
						{#if lesson.last_request_id !== lesson.first_request_id}
							<DeliveryRequestLink
								{sessionId}
								requestId={lesson.last_request_id}
								label={`#${lesson.last_request_id}`}
							/>
						{/if}
					</li>
				{/each}
			</ul>
		</section>
	{/if}

	{#if deliveredTopics.length > 0}
		<section class="sdc-section" aria-label="Topics delivered">
			<h4 class="sdc-heading">
				{commonState ? DELIVERED_HEADING[commonState] : 'Topics delivered'} ({deliveredTopics.length})
			</h4>
			<ul class="sdc-list" role="list">
				{#each deliveredTopics as topic (topic.topic)}
					<li class="sdc-row" data-slot="session-delivery-topic" data-state={topic.state}>
						<div class="sdc-row__head">
							<span class="sdc-name">{topic.topic}</span>
							{#if !commonState}
								<Badge variant={topicVariant(topic)}>{TOPIC_LABEL[topic.state]}</Badge>
							{/if}
							<span class="sdc-dim">{availableText(topic)}</span>
						</div>
						{#if topic.recall_request_ids.length > 0}
							<div class="sdc-row__foot">
								{#each topic.recall_request_ids as requestId (requestId)}
									<DeliveryRequestLink {sessionId} {requestId} />
								{/each}
							</div>
						{/if}
					</li>
				{/each}
			</ul>
		</section>
	{/if}

	{#if undeliveredTopics.length > 0}
		<section class="sdc-section" aria-label="Topics available, not delivered">
			<h4 class="sdc-heading">Available, not delivered ({undeliveredTopics.length})</h4>
			<p class="sdc-names" data-slot="session-delivery-undelivered">
				{#each undeliveredTopics as topic (topic.topic)}
					<span class="sdc-chip">
						<span class="sdc-name">{topic.topic}</span>
						<span class="sdc-dim">
							{topic.available_project_lessons + topic.available_shared_lessons}
						</span>
					</span>
				{/each}
			</p>
		</section>
	{/if}

	{#if data.skills.length > 0}
		<section class="sdc-section" aria-label="Skills loaded">
			<h4 class="sdc-heading">Skills loaded ({data.skills.length})</h4>
			<ul class="sdc-list" role="list">
				{#each data.skills as skill (skill.name ?? 'unnamed')}
					<li class="sdc-row" data-slot="session-delivery-skill" data-state={skill.state}>
						<div class="sdc-row__head">
							<span class="sdc-name">{skill.name ?? 'unnamed skill'}</span>
							<Badge variant={skill.state === 'loaded' ? 'chip-active' : 'chip-error'}>
								{skill.state === 'loaded' ? 'loaded' : 'load failed'}
							</Badge>
							<span class="sdc-dim">
								{plural(skill.load_count, 'load')}
								{#if skill.error_count > 0}, {skill.error_count} failed{/if}
								· first {formatRelative(skill.first_loaded_at)}
							</span>
						</div>
						<div class="sdc-row__foot">
							<DeliveryRequestLink {sessionId} requestId={skill.first_request_id} />
						</div>
					</li>
				{/each}
			</ul>
		</section>
	{/if}

	{#if data.recall_tool_calls.length > 0}
		<section class="sdc-section" aria-label="Recall calls">
			<h4 class="sdc-heading">Recall calls the session made ({data.recall_tool_calls.length})</h4>
			<ul class="sdc-list" role="list">
				{#each data.recall_tool_calls as call (call.tool_name)}
					<li class="sdc-row" data-slot="session-delivery-recall-call">
						<div class="sdc-row__head">
							<span class="sdc-name">{call.tool_name}</span>
							<Badge variant="tag-default">{plural(call.call_count, 'call')}</Badge>
							{#if call.error_count > 0}
								<Badge variant="chip-error">{call.error_count} failed</Badge>
							{/if}
						</div>
						<div class="sdc-row__foot">
							<DeliveryRequestLink {sessionId} requestId={call.first_request_id} />
						</div>
					</li>
				{/each}
			</ul>
		</section>
	{/if}
</div>

<style>
	.sdc {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	.sdc-section {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.sdc-heading {
		margin: 0;
		font-family: var(--font-mono, monospace);
		font-size: var(--text-xs);
		font-weight: var(--weight-display);
		text-transform: uppercase;
		letter-spacing: var(--track-display);
		color: var(--text-2);
	}
	.sdc-list {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.sdc-line {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--space-2);
		font-size: var(--text-sm);
	}
	.sdc-list--lines {
		gap: var(--space-1);
	}
	.sdc-row {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		border: var(--hairline) solid var(--line);
		border-radius: var(--r-tol);
		padding: var(--space-2) var(--space-3);
		background: var(--surface-2);
	}
	.sdc-row[data-state='recalled'],
	.sdc-row[data-state='loaded'] {
		border-color: var(--cyan-border);
	}
	.sdc-row__head,
	.sdc-row__foot {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.sdc-name {
		font-family: var(--font-mono, monospace);
		font-size: var(--text-sm);
		color: var(--text-1);
	}
	.sdc-dim {
		font-size: var(--text-xs);
		color: var(--text-3);
	}
	.sdc-names {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-3);
		margin: 0;
	}
	.sdc-chip {
		display: inline-flex;
		gap: var(--space-1);
		align-items: baseline;
	}
</style>
