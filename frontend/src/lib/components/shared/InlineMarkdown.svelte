<!--
@component
Text on one line through the app's markdown renderer (`parseSimpleMarkdown`): `code` spans, bold and
links come out as such and nothing else changes. For a statement or title that sits in a row beside
other text, where `MarkdownText`'s blocks would break the line. Several lines of the source join with
a space. Nothing is emitted as raw HTML.
-->
<script lang="ts">
	import { parseSimpleMarkdown, type MdSegment } from '$lib/markdown/simpleMarkdown';

	interface Props {
		text: string;
	}

	const { text }: Props = $props();

	const segments = $derived.by<MdSegment[]>(() => {
		const out: MdSegment[] = [];
		for (const block of parseSimpleMarkdown(text)) {
			if (out.length > 0) out.push({ text: ' ', bold: false, code: false, href: null });
			if (block.kind === 'code') {
				out.push({ text: block.text, bold: false, code: true, href: null });
			} else {
				out.push(...block.segments);
			}
		}
		return out;
	});
</script>

<!-- prettier-ignore -->
{#each segments as seg, i (i)}{#if seg.href !== null}<a class="im-link" href={seg.href} target="_blank" rel="external noopener noreferrer">{seg.text}</a>{:else if seg.code}<code class="im-code">{seg.text}</code>{:else if seg.bold}<strong class="im-bold">{seg.text}</strong>{:else}{seg.text}{/if}{/each}

<style>
	.im-code {
		font-family: var(--font-mono);
		font-size: 0.92em;
		padding: 0 var(--space-1);
		background: var(--surface-2);
		color: var(--data-teal-fg);
		box-shadow: inset 0 0 0 var(--hairline) var(--border-default);
	}

	.im-bold {
		font-weight: 700;
		color: var(--text-strong);
	}

	.im-link {
		color: var(--interactive-active-fg);
		text-decoration: underline;
		text-underline-offset: 2px;
	}
</style>
