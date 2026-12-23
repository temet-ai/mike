<script lang="ts">
	import { tick, untrack } from 'svelte';
	import { browser } from '$app/env';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import { resolvedPathWithSearch, resolveStatic } from '$lib/resolveHref';
	import {
		AlertTriangle,
		BookOpen,
		Braces,
		Compass,
		ExternalLink,
		Filter,
		History,
		Home,
		MessageSquare,
		Pin,
		Search,
		Settings,
		X,
		ArrowUp,
		ArrowDown,
		CornerDownLeft,
		Sparkles,
		Star
	} from '@lucide/svelte';
	import * as Dialog from '$lib/components/ui/dialog';
	import { shellState } from '$lib/stores/shellState.svelte';
	import { match } from '$lib/utils/fuzzyMatch';
	import { listSessions, ApiError } from '$lib/api';
	import { getFeatures, type FeatureDto } from '$lib/api/settings';
	import type { SessionSummary } from '$lib/types';
	import { shortSessionId } from '$lib/format';
	import { folderName, sessionDisplayName, sessionWhere } from '$lib/sessionName';
	import { SETTINGS_DESTINATIONS, SETTINGS_HINTS } from '$lib/settings/destinations';
	import { FEATURE_COPY, OTHER_PAGE_FEATURES, featureCopy } from '$lib/settings/featureCopy';
	import { REPO_BASE, PROJECT_DOCS } from '$lib/help/externalDocs';
	import { projectNames } from '$lib/projectNames.svelte';
	import { NAV, type NavHref } from './destinationNav';

	type SectionId = 'sessions' | 'recent' | 'pages' | 'settings' | 'actions' | 'help';

	const SESSION_SEARCH_MIN_QUERY = 2;
	const SESSION_SEARCH_DEBOUNCE_MS = 200;
	const SESSION_SEARCH_MAX_HITS = 50;

	interface BaseEntry {
		id: string;
		section: SectionId;
		title: string;
		description: string;
		icon: typeof Home;
		keywords?: string;
		/** Words of the query that matched inside a session's content, shown under the description. */
		matched?: string;
		search?: string;
		disabled?: boolean;
		disabledReason?: string;
	}

	type ActionFn = () => void | Promise<void>;

	type KnownPathname =
		| '/'
		| '/projects'
		| '/sessions'
		| '/agents'
		| '/prompts'
		| '/analysis'
		| '/code-findings'
		| '/tools#errors'
		| '/diagnostics/agent-dispatches'
		| '/diagnostics/prompt-cache'
		| '/diagnostics/memory'
		| '/prompts/volatile-lines'
		| '/help/glossary'
		| NavHref
		| (typeof SETTINGS_DESTINATIONS)[number]['href'];

	type Entry =
		| (BaseEntry & { kind: 'route'; href: KnownPathname })
		| (BaseEntry & { kind: 'action'; run: ActionFn })
		| (BaseEntry & { kind: 'external'; href: string });

	const RECENT_STORAGE_KEY = 'mike:cmdk-recent';
	const RECENT_MAX = 5;

	interface RecentEntry {
		id: string;
		title: string;
		description: string;
		href: KnownPathname;
		search?: string;
	}

	function readRecent(): RecentEntry[] {
		if (!browser) return [];
		try {
			const raw = window.localStorage.getItem(RECENT_STORAGE_KEY);
			if (!raw) return [];
			const parsed = JSON.parse(raw) as unknown;
			if (!Array.isArray(parsed)) return [];
			return parsed
				.filter(
					(r): r is RecentEntry =>
						r !== null &&
						typeof r === 'object' &&
						typeof (r as RecentEntry).id === 'string' &&
						typeof (r as RecentEntry).title === 'string' &&
						typeof (r as RecentEntry).description === 'string' &&
						typeof (r as RecentEntry).href === 'string'
				)
				.slice(0, RECENT_MAX);
		} catch {
			return [];
		}
	}

	function writeRecent(list: RecentEntry[]): void {
		if (!browser) return;
		try {
			window.localStorage.setItem(RECENT_STORAGE_KEY, JSON.stringify(list.slice(0, RECENT_MAX)));
		} catch {
			// Storage may be unavailable; keep the current in-memory state.
		}
	}

	let recentList = $state<RecentEntry[]>([]);

	function refreshRecentFromStorage(): void {
		recentList = readRecent();
	}

	function pushRecent(entry: RecentEntry): void {
		const dedup = recentList.filter((r) => r.id !== entry.id);
		const next = [entry, ...dedup].slice(0, RECENT_MAX);
		recentList = next;
		writeRecent(next);
	}

	/** What a settings tab holds, taken from the sidebar's own line for it; a tab it does not describe shows none. */
	const NAV_HINTS = new Map<string, string>(
		NAV.flatMap((g) => g.items.map((i) => [i.href, i.hint]))
	);

	/** Where a switch sits on the General page: its section, by the scope the server gives it and by whether tether serves it. */
	function generalSection(key: string, scope: 'session' | 'global' | undefined): string {
		if (key.startsWith('client_serves_')) return 'Served by tether';
		return scope === 'session' ? 'Session features' : 'Global settings';
	}

	function buildSettingsEntries(features: ReadonlyArray<FeatureDto>): Entry[] {
		const scopes = Object.fromEntries(features.map((f) => [f.key, f.scope]));
		const declaredByAPart = features.filter(
			(f) => !(f.key in FEATURE_COPY) && !(f.key in OTHER_PAGE_FEATURES)
		);
		return [
			...SETTINGS_DESTINATIONS.map<Entry>((d) => ({
				kind: 'route',
				id: `settings:${d.href}`,
				section: 'settings',
				title: d.href === '/settings' ? 'Settings' : `${d.label} settings`,
				description:
					d.href === '/settings'
						? 'General settings and switches'
						: (NAV_HINTS.get(d.href) ?? SETTINGS_HINTS[d.href] ?? ''),
				keywords: 'settings',
				icon: d.icon,
				href: d.href
			})),
			...[
				...Object.entries(FEATURE_COPY),
				...declaredByAPart.map((f) => [f.key, featureCopy(f)] as const),
				...Object.entries(OTHER_PAGE_FEATURES)
			].map<Entry>(([key, f]) => ({
				kind: 'route',
				id: `setting:${key}`,
				section: 'settings',
				title: f.label,
				// A switch's row is its name and where it lives; its description is searched, not listed.
				description:
					'page' in f ? `${f.page} settings` : `General › ${generalSection(key, scopes[key])}`,
				keywords: `settings switch ${f.description} ${f.find ?? ''}`,
				icon: Settings,
				href: '/settings',
				search: `?find=${encodeURIComponent(f.label)}`
			}))
		];
	}

	let features = $state<FeatureDto[]>([]);
	const SETTINGS_ENTRIES = $derived(buildSettingsEntries(features));

	$effect(() => {
		if (!shellState.commandPaletteOpen) return;
		void getFeatures()
			.then((rows) => {
				features = rows;
			})
			.catch(() => {
				// Without the list a switch's hint falls back to the General page's global section.
			});
	});

	/** Every sidebar destination (one list, the sidebar's own), then the pages only the palette reaches. */
	const PAGES: ReadonlyArray<{
		id: string;
		title: string;
		description: string;
		href: KnownPathname;
		icon: typeof Home;
	}> = [
		...NAV.flatMap((g) => g.items)
			.filter((i) => !i.href.startsWith('/settings'))
			.map((i) => ({
				id: `page:${i.href}`,
				title: i.label,
				description: i.hint,
				href: i.href as KnownPathname,
				icon: i.icon as typeof Home
			})),
		{
			id: 'page:tool-errors',
			title: 'Tool errors',
			description: 'Only the calls that failed',
			href: '/tools#errors',
			icon: AlertTriangle
		},
		{
			id: 'page:volatile-lines',
			title: 'Volatile lines',
			description: 'Patterns that match per-session text in prompts',
			href: '/prompts/volatile-lines',
			icon: Braces
		}
	];

	const HELP: ReadonlyArray<{
		id: string;
		title: string;
		description: string;
		href: string;
		icon: typeof ExternalLink;
		external?: boolean;
	}> = [
		...PROJECT_DOCS.map((document) => ({
			id: `help:${document.href}`,
			title: document.label,
			description: document.description,
			href: document.href,
			icon: BookOpen
		})),
		{
			id: 'help:repo',
			title: 'Open GitHub repo',
			description: 'Source code, releases, contribution notes.',
			href: REPO_BASE,
			icon: ExternalLink,
			external: true
		},
		{
			id: 'help:glossary',
			title: 'Open glossary',
			description: 'In-app vocabulary reference.',
			href: '/help/glossary',
			icon: BookOpen
		}
	];

	const currentSessionId = $derived(page.params['sessionId'] ?? null);

	function buildActions(): Entry[] {
		const actions: Entry[] = [];

		actions.push({
			kind: 'action',
			id: 'action:help-drawer',
			section: 'actions',
			title: 'Open Help drawer',
			description: 'Documentation, repository, and capture diagnostics.',
			icon: Compass,
			run: () => {
				shellState.helpDrawerOpen = true;
			}
		});

		actions.push({
			kind: 'action',
			id: 'action:pin-session',
			section: 'actions',
			title: 'Pin current session',
			description: currentSessionId ? 'Pin the session you are viewing.' : 'Open a session first.',
			icon: Pin,
			disabled: currentSessionId === null,
			disabledReason: 'Available on session detail pages.',
			run: async () => {
				if (currentSessionId === null) return;
				try {
					const { patchSessionPin } = await import('$lib/api');
					await patchSessionPin(currentSessionId, true);
				} catch {
					// A failed pin request must not optimistically mark the session as pinned.
				}
			}
		});

		actions.push({
			kind: 'action',
			id: 'action:filter-workbench',
			section: 'actions',
			title: 'Open filter workbench',
			description: 'Write and manage rewrite rules',
			icon: Filter,
			run: () => {
				void goto(resolve('/filter/workbench'));
			}
		});

		return actions;
	}

	const actions = $derived(buildActions());

	const allEntries = $derived<Entry[]>([
		...recentList.map<Entry>((r) => ({
			kind: 'route',
			id: `recent:${r.id}`,
			section: 'recent',
			title: r.title,
			description: r.description,
			icon: History,
			href: r.href,
			search: r.search
		})),
		...PAGES.map<Entry>((p) => ({
			kind: 'route',
			id: p.id,
			section: 'pages',
			title: p.title,
			description: p.description,
			icon: p.icon,
			href: p.href
		})),
		...SETTINGS_ENTRIES,
		...actions,
		...HELP.map<Entry>((h) =>
			h.external
				? {
						kind: 'external',
						id: h.id,
						section: 'help',
						title: h.title,
						description: h.description,
						icon: h.icon,
						href: h.href
					}
				: {
						kind: 'route',
						id: h.id,
						section: 'help',
						title: h.title,
						description: h.description,
						icon: h.icon,
						href: h.href as KnownPathname
					}
		)
	]);

	let query = $state('');

	const queryTrimmed = $derived(query.trim());

	let sessionHits = $state<SessionSummary[]>([]);
	let sessionSearchLoading = $state(false);
	let sessionSearchError = $state<string | null>(null);
	let sessionSearchTimer: ReturnType<typeof setTimeout> | null = null;
	let sessionSearchSeq = 0;

	function clearSessionSearchTimer(): void {
		if (sessionSearchTimer !== null) {
			clearTimeout(sessionSearchTimer);
			sessionSearchTimer = null;
		}
	}

	function resetSessionSearch(): void {
		clearSessionSearchTimer();
		sessionHits = [];
		sessionSearchLoading = false;
		sessionSearchError = null;
		sessionSearchSeq += 1;
	}

	async function runSessionSearch(rawQuery: string, seq: number): Promise<void> {
		try {
			const fetched = await listSessions({
				search: rawQuery,
				limit: SESSION_SEARCH_MAX_HITS
			});
			if (seq !== sessionSearchSeq) return;
			sessionHits = fetched.slice(0, SESSION_SEARCH_MAX_HITS);
			sessionSearchError = null;
		} catch (err) {
			if (seq !== sessionSearchSeq) return;
			sessionSearchError = err instanceof ApiError ? err.message : String(err);
			sessionHits = [];
		} finally {
			if (seq === sessionSearchSeq) {
				sessionSearchLoading = false;
			}
		}
	}

	$effect(() => {
		const q = queryTrimmed;
		if (q.length < SESSION_SEARCH_MIN_QUERY) {
			untrack(() => resetSessionSearch());
			return;
		}
		untrack(() => {
			clearSessionSearchTimer();
			sessionSearchTimer = setTimeout(() => {
				sessionSearchTimer = null;
				const seq = ++sessionSearchSeq;
				sessionSearchLoading = true;
				void runSessionSearch(q, seq);
			}, SESSION_SEARCH_DEBOUNCE_MS);
		});
	});

	/**
	 * The inspect API's `search` matches a whole session id or a title, never the start of an id, so an
	 * id typed in part is matched here against the newest sessions, a few pages at a time and kept for a minute.
	 */
	const ID_PREFIX_RE = /^[0-9a-f]{4,}(?:-[0-9a-f]+)*$/i;
	const ID_SCAN_PAGE = 200;
	const ID_SCAN_PAGES = 5;
	const ID_SCAN_TTL_MS = 60_000;
	let idScan = $state<{ at: number; sessions: SessionSummary[] } | null>(null);
	let idScanning: Promise<void> | null = null;

	async function scanSessionIds(): Promise<void> {
		if (idScan !== null && Date.now() - idScan.at < ID_SCAN_TTL_MS) return;
		if (idScanning !== null) return idScanning;
		idScanning = (async () => {
			const all: SessionSummary[] = [];
			try {
				for (let page = 0; page < ID_SCAN_PAGES; page += 1) {
					const rows = await listSessions({ offset: page * ID_SCAN_PAGE, limit: ID_SCAN_PAGE });
					all.push(...rows);
					if (rows.length < ID_SCAN_PAGE) break;
				}
				idScan = { at: Date.now(), sessions: all };
			} catch {
				idScan = { at: Date.now(), sessions: all };
			} finally {
				idScanning = null;
			}
		})();
		return idScanning;
	}

	$effect(() => {
		const q = queryTrimmed;
		if (q.length >= SESSION_SEARCH_MIN_QUERY) untrack(() => void scanSessionIds());
	});

	const idPrefixHits = $derived.by<SessionSummary[]>(() => {
		const q = queryTrimmed.toLowerCase();
		if (!ID_PREFIX_RE.test(q) || idScan === null) return [];
		return idScan.sessions.filter((sess) => sess.id.toLowerCase().startsWith(q));
	});

	/**
	 * Sessions whose display name or working folder holds every word of the query. The API's `search`
	 * sees titles and ids only, so a session called after its folder ("ask-kit") is found here.
	 */
	const nameHits = $derived.by<SessionSummary[]>(() => {
		const tokens = queryTrimmed.toLowerCase().split(/\s+/).filter(Boolean);
		if (tokens.length === 0 || idScan === null) return [];
		return idScan.sessions
			.filter((sess) => {
				const hay =
					`${sessionDisplayName(sess)} ${folderName(sess.cwd) ?? ''} ${sess.project ? projectNames.name(sess.project) : ''}`.toLowerCase();
				return tokens.every((t) => hay.includes(t));
			})
			.slice(0, SESSION_SEARCH_MAX_HITS);
	});

	/** Where in a session a free-text query matched, for sessions the API returned that are not an id match. */
	function contentMatch(sess: SessionSummary, q: string): string | undefined {
		const needle = q.toLowerCase();
		if (sess.title?.toLowerCase().includes(needle)) return undefined;
		if (sessionDisplayName(sess).toLowerCase().includes(needle)) return undefined;
		if (folderName(sessionWhere(sess))?.toLowerCase().includes(needle))
			return `“${q}” in the folder`;
		if (sess.originating_operator_prompt?.toLowerCase().includes(needle)) {
			return `“${q}” in the first prompt`;
		}
		if (sess.narrative_overview?.toLowerCase().includes(needle)) {
			return `“${q}” in the session overview`;
		}
		return `“${q}” in the session's requests`;
	}

	const sessionHitEntries = $derived<Entry[]>(
		[
			...idPrefixHits,
			...[...sessionHits, ...nameHits].filter(
				(hit, i, all) =>
					!idPrefixHits.some((sess) => sess.id === hit.id) &&
					all.findIndex((other) => other.id === hit.id) === i
			)
		].map((sess) => {
			const isIdMatch = idPrefixHits.some((hit) => hit.id === sess.id);
			const where = sess.cwd ?? projectNames.place(sess.project);
			const name = sessionDisplayName(sess);
			const descParts: string[] = [];
			if (name !== shortSessionId(sess.id)) descParts.push(shortSessionId(sess.id));
			if (where && name !== folderName(where)) descParts.push(where);
			descParts.push(`${sess.request_count} request${sess.request_count === 1 ? '' : 's'}`);
			return {
				kind: 'route',
				id: `session:${sess.id}`,
				section: 'sessions',
				title: name,
				description: descParts.join(' · '),
				matched: isIdMatch ? undefined : contentMatch(sess, queryTrimmed),
				icon: MessageSquare,
				href: `/sessions/${encodeURIComponent(sess.id)}` as KnownPathname
			};
		})
	);

	/** How well an entry's title matches: 4 exact, 3 starts with it, 2 holds it (or every word), 1 only its description or search words. */
	function titleTier(q: string, e: Entry): number {
		const needle = q.toLowerCase();
		const title = e.title.toLowerCase();
		if (title === needle) return 4;
		if (title.startsWith(needle)) return 3;
		const tokens = needle.split(/\s+/).filter(Boolean);
		if (title.includes(needle) || tokens.every((t) => title.includes(t))) return 2;
		return 1;
	}

	/** Where a query matched an entry that is not matched by its title, so the row says why it is listed. */
	function entryMatchedIn(q: string, e: Entry): string | undefined {
		// A settings row already says where it lives; why it matched adds nothing to that.
		if (e.matched !== undefined || e.section === 'settings' || titleTier(q, e) > 1)
			return undefined;
		const tokens = q.toLowerCase().split(/\s+/).filter(Boolean);
		const words = tokens.join(' ');
		if (tokens.every((t) => e.description.toLowerCase().includes(t))) {
			return `“${words}” in the description`;
		}
		// "settings" and "switch" sit on every setting's search words; naming them says nothing.
		const named = tokens.filter((t) => !['settings', 'switch'].includes(t));
		if (
			named.length > 0 &&
			named.every((t) =>
				`${e.title} ${e.description} ${e.keywords ?? ''}`.toLowerCase().includes(t)
			)
		) {
			return `“${words}” in its search words`;
		}
		return undefined;
	}

	/**
	 * A query's words must each appear whole inside an entry's text (a substring, so "recall" finds "Recall"
	 * but not "Tool errors"); only when no entry matches that way do scattered letters count. Title hits lead
	 * descriptions and search words, in every group.
	 */
	function rankEntries(q: string, entries: readonly Entry[]): Entry[] {
		const tokens = q.toLowerCase().split(/\s+/).filter(Boolean);
		const hay = (e: Entry) => `${e.title} ${e.description} ${e.keywords ?? ''}`.toLowerCase();
		const strict = entries.filter((e) => tokens.every((t) => hay(e).includes(t)));
		if (strict.length === 0) {
			// Scattered letters only rescue a misspelt title; they never list a setting by its description.
			return match(q, entries, (e) => e.title).map((r) => r.item);
		}
		return strict
			.map((e, i) => ({ e, i, t: titleTier(q, e) }))
			.sort((a, b) => b.t - a.t || a.i - b.i)
			.map((r) => ({ ...r.e, matched: entryMatchedIn(q, r.e) }) as Entry);
	}

	/** Sessions lead only when the query reads as the start of a session id. */
	const sessionsFirst = $derived(ID_PREFIX_RE.test(queryTrimmed));

	const visibleEntries = $derived.by(() => {
		const q = queryTrimmed;
		if (q.length === 0) return allEntries;
		return [...sessionHitEntries, ...rankEntries(q, allEntries)];
	});

	const SECTION_ORDER: Array<{ id: SectionId; label: string }> = [
		{ id: 'recent', label: 'Recent' },
		{ id: 'pages', label: 'Pages' },
		{ id: 'settings', label: 'Settings' },
		{ id: 'actions', label: 'Actions' },
		{ id: 'help', label: 'Help' }
	];

	const groupedSections = $derived.by<Array<{ id: SectionId; label: string; entries: Entry[] }>>(
		() => {
			if (queryTrimmed.length === 0) {
				return SECTION_ORDER.map((o) => ({
					id: o.id,
					label: o.label,
					entries: visibleEntries.filter((e) => e.section === o.id)
				})).filter((s) => s.entries.length > 0);
			}
			const q = queryTrimmed;
			const sessionEntries = visibleEntries.filter((e) => e.section === 'sessions');
			const candidates: Array<{
				id: SectionId;
				label: string;
				entries: Entry[];
				best: number;
				order: number;
			}> = [];
			SECTION_ORDER.forEach((o, order) => {
				const entries = visibleEntries.filter((e) => e.section === o.id);
				if (entries.length === 0) return;
				const best = Math.max(...entries.map((e) => titleTier(q, e)));
				candidates.push({
					id: o.id,
					label: `${o.label} · ${entries.length}`,
					entries,
					best,
					order
				});
			});
			if (sessionEntries.length > 0) {
				const best = Math.max(...sessionEntries.map((e) => titleTier(q, e)));
				candidates.push({
					id: 'sessions',
					label: `Sessions · ${sessionEntries.length}`,
					entries: sessionEntries,
					best: sessionsFirst ? 99 : best,
					order: 2.5
				});
			}
			return candidates
				.sort((a, b) => b.best - a.best || a.order - b.order)
				.map(({ id, label, entries }) => ({ id, label, entries }));
		}
	);

	const flatVisibleEntries = $derived.by<Entry[]>(() => {
		const out: Entry[] = [];
		for (const section of groupedSections) {
			for (const entry of section.entries) {
				out.push(entry);
			}
		}
		return out;
	});

	let selectedIndex = $state(0);
	let inputEl = $state<HTMLInputElement | null>(null);
	let resultsEl = $state<HTMLDivElement | null>(null);
	let listboxId = 'cmdk-listbox';

	function rowId(entry: Entry): string {
		return `cmdk-opt-${entry.id.replace(/[^a-zA-Z0-9_-]/g, '_')}`;
	}

	function ensureSelectionInRange(): void {
		const len = flatVisibleEntries.length;
		if (len === 0) {
			selectedIndex = 0;
			return;
		}
		if (selectedIndex >= len) selectedIndex = 0;
		if (selectedIndex < 0) selectedIndex = len - 1;
	}

	$effect(() => {
		void flatVisibleEntries.length;
		untrack(() => ensureSelectionInRange());
	});

	function selectByDelta(delta: number): void {
		const len = flatVisibleEntries.length;
		if (len === 0) return;
		const next = (selectedIndex + delta + len) % len;
		selectedIndex = next;
		queueMicrotask(() => {
			const target = flatVisibleEntries[selectedIndex];
			if (!target) return;
			const el = document.getElementById(rowId(target));
			el?.scrollIntoView({ block: 'nearest' });
		});
	}

	async function activateEntry(entry: Entry): Promise<void> {
		if (entry.disabled) return;

		if (entry.kind === 'route' && entry.section !== 'recent') {
			pushRecent({
				id: entry.id,
				title: entry.title,
				description: entry.description,
				href: entry.href,
				search: entry.search
			});
		}

		shellState.commandPaletteOpen = false;

		if (entry.kind === 'route') {
			await goto(resolvedPathWithSearch(resolveStatic(entry.href), entry.search ?? ''));
		} else if (entry.kind === 'external') {
			if (typeof window !== 'undefined') {
				window.open(entry.href, '_blank', 'noopener,noreferrer');
			}
		} else if (entry.kind === 'action') {
			await entry.run();
		}
	}

	function handleKeydown(event: KeyboardEvent): void {
		if (
			!shellState.commandPaletteOpen ||
			event.isComposing ||
			(event.target !== inputEl && event.target !== resultsEl)
		)
			return;

		switch (event.key) {
			case 'ArrowDown': {
				event.preventDefault();
				selectByDelta(1);
				break;
			}
			case 'ArrowUp': {
				event.preventDefault();
				selectByDelta(-1);
				break;
			}
			case 'Home': {
				if (event.target === inputEl) break;
				event.preventDefault();
				selectedIndex = 0;
				break;
			}
			case 'End': {
				if (event.target === inputEl) break;
				event.preventDefault();
				selectedIndex = flatVisibleEntries.length - 1;
				break;
			}
			case 'Enter': {
				event.preventDefault();
				const entry = flatVisibleEntries[selectedIndex];
				if (entry) void activateEntry(entry);
				break;
			}
			case 'Tab':
				break;
			default:
				break;
		}
	}

	function handleOpenChange(open: boolean): void {
		shellState.commandPaletteOpen = open;
	}

	$effect(() => {
		if (!shellState.commandPaletteOpen) {
			untrack(() => resetSessionSearch());
			return;
		}
		untrack(() => {
			refreshRecentFromStorage();
			query = '';
			selectedIndex = 0;
			resetSessionSearch();
		});
		void tick().then(() => {
			inputEl?.focus();
		});
	});

	const activeOptionId = $derived.by(() => {
		const entry = flatVisibleEntries[selectedIndex];
		return entry ? rowId(entry) : undefined;
	});
</script>

<svelte:window onkeydown={handleKeydown} />

<Dialog.Root open={shellState.commandPaletteOpen} onOpenChange={handleOpenChange}>
	<Dialog.Content class="!p-0 !gap-0 cmdk-content" scrollBody={false} showCloseButton={false}>
		<Dialog.Title class="sr-only">Command palette</Dialog.Title>
		<Dialog.Description class="sr-only">
			Search pages, sessions, actions and help. Use the up and down arrow keys to choose a result,
			then Enter to open it.
		</Dialog.Description>

		<div class="cmdk-search">
			<Search class="size-4 text-[var(--text-3)]" aria-hidden="true" />
			<input
				bind:this={inputEl}
				bind:value={query}
				type="text"
				aria-label="Search pages, sessions and commands"
				role="combobox"
				placeholder="Search pages, sessions, actions…"
				autocomplete="off"
				autocapitalize="off"
				spellcheck="false"
				aria-expanded="true"
				aria-controls={listboxId}
				aria-activedescendant={activeOptionId}
				aria-autocomplete="list"
			/>
			<Dialog.Close class="cmdk-close" aria-label="Close command palette">
				<X class="size-4" aria-hidden="true" />
			</Dialog.Close>
		</div>

		<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
		<div
			bind:this={resultsEl}
			class="cmdk-body"
			role="region"
			tabindex="0"
			aria-label="Command results"
		>
			{#if sessionSearchError !== null}
				<div class="cmdk-search-status" role="alert" data-slot="cmdk-search-error">
					Sessions search failed: {sessionSearchError}
				</div>
			{:else if sessionSearchLoading}
				<div class="cmdk-search-status" data-slot="cmdk-search-loading">Searching sessions…</div>
			{/if}
			{#if flatVisibleEntries.length === 0}
				<div class="cmdk-empty" role="status">
					<Sparkles class="size-3.5 text-[var(--text-3)]" aria-hidden="true" />
					<span>No matches for “{queryTrimmed}”.</span>
					<span class="cmdk-empty-hint">Try a page name, session ID or project.</span>
				</div>
			{/if}
			<ul id={listboxId} role="listbox" aria-label="Command palette results" class="cmdk-list">
				{#each groupedSections as section (section.id)}
					<li class="cmdk-section" role="presentation">
						<div class="cmdk-section-label" id={`cmdk-section-${section.id}`} role="presentation">
							{section.label}
						</div>
						<ul
							class="cmdk-section-list"
							role="group"
							aria-labelledby={`cmdk-section-${section.id}`}
						>
							{#each section.entries as entry (entry.id)}
								{@const flatIdx = flatVisibleEntries.indexOf(entry)}
								{@const isSelected = flatIdx === selectedIndex}
								<li
									id={rowId(entry)}
									role="option"
									aria-selected={isSelected}
									aria-disabled={entry.disabled || undefined}
									class="cmdk-row"
									class:cmdk-row--selected={isSelected}
									class:cmdk-row--disabled={entry.disabled}
									onmousemove={() => {
										selectedIndex = flatIdx;
									}}
									onclick={() => {
										if (!entry.disabled) void activateEntry(entry);
									}}
									onkeydown={(e) => {
										if (e.key === 'Enter' || e.key === ' ') {
											if (!entry.disabled) {
												e.preventDefault();
												void activateEntry(entry);
											}
										}
									}}
								>
									<entry.icon class="size-4 cmdk-row-icon" aria-hidden="true" />
									<span class="cmdk-row-text">
										<span class="cmdk-row-title">
											<span class="cmdk-row-name" title={entry.title}>{entry.title}</span>
											{#if entry.kind === 'external'}
												<ExternalLink class="size-3 cmdk-row-external" aria-hidden="true" />
											{/if}
										</span>
										{#if entry.disabled ? entry.disabledReason || entry.description : entry.description}
											<span class="cmdk-row-desc">
												{entry.disabled && entry.disabledReason
													? entry.disabledReason
													: entry.description}
											</span>
										{/if}
										{#if entry.matched}
											<span class="cmdk-row-desc" data-slot="cmdk-row-matched">
												{entry.matched}
											</span>
										{/if}
									</span>
									{#if entry.section === 'recent'}
										<Star class="size-3 cmdk-row-recent" aria-hidden="true" />
									{/if}
								</li>
							{/each}
						</ul>
					</li>
				{/each}
			</ul>
		</div>

		<div class="cmdk-foot" aria-hidden="true">
			<span class="cmdk-foot-keys">
				<kbd class="cmdk-kbd"><ArrowUp class="size-3" /></kbd><kbd class="cmdk-kbd">
					<ArrowDown class="size-3" />
				</kbd>
				navigate
			</span>
			<span class="cmdk-foot-keys">
				<kbd class="cmdk-kbd"><CornerDownLeft class="size-3" /></kbd>
				select
			</span>
			<span class="cmdk-foot-keys">
				<kbd class="cmdk-kbd">esc</kbd>
				close
			</span>
		</div>
	</Dialog.Content>
</Dialog.Root>

<style>
	:global(.cmdk-content) {
		display: flex;
		flex-direction: column;
		max-width: min(40rem, calc(100vw - 2 * var(--space-4)));
		max-height: min(80dvh, 40rem);
		overflow: hidden;
		scrollbar-gutter: auto;
	}

	.cmdk-search {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		padding: var(--space-3) var(--space-4);
		border-bottom: 1px solid var(--border-subtle);
		background: var(--surface-card);
	}
	.cmdk-search input {
		flex: 1 1 auto;
		min-width: 0;
		background: transparent;
		border: none;
		outline: none;
		color: var(--text-strong);
		font-size: var(--text-lg);
		line-height: 1.4;
		padding: 0;
	}
	.cmdk-search input::placeholder {
		color: var(--text-3);
	}

	.cmdk-body {
		flex: 1 1 auto;
		min-height: 0;
		overflow-y: auto;
		overscroll-behavior: contain;
		scrollbar-gutter: stable;
		padding: var(--space-2) 0;
	}

	.cmdk-empty {
		flex-wrap: wrap;
		overflow-wrap: anywhere;
		display: flex;
		align-items: center;
		gap: var(--space-2);
		padding: var(--space-5);
		font-size: var(--text-md);
		color: var(--text-2);
	}

	.cmdk-search-status {
		padding: var(--space-2) var(--space-4);
		font-size: var(--text-sm);
		color: var(--text-3);
		font-style: italic;
	}
	.cmdk-search-status[role='alert'] {
		color: var(--status-danger-fg);
	}

	.cmdk-list {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
	}

	.cmdk-section {
		padding: var(--space-1) 0;
	}
	.cmdk-section + .cmdk-section {
		border-top: 1px solid var(--border-subtle);
	}
	.cmdk-section-label {
		padding: var(--space-2) var(--space-4) var(--space-1);
		font-family: var(--font-machine);
		font-size: var(--text-xs);
		font-weight: 600;
		text-transform: uppercase;
		letter-spacing: var(--track-machine);
		color: var(--text-3);
	}
	.cmdk-section-list {
		list-style: none;
		margin: 0;
		padding: 0 var(--space-2);
		display: flex;
		flex-direction: column;
		gap: 1px;
	}

	.cmdk-row {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		padding: var(--space-2) var(--space-3);
		border-radius: var(--r-tol);
		cursor: pointer;
		transition:
			background var(--dur-1) var(--ease-snap),
			color var(--dur-1) var(--ease-snap);
	}
	.cmdk-row--selected {
		background: var(--funk-cyan-dim);
	}
	.cmdk-row--disabled {
		cursor: not-allowed;
		opacity: 0.55;
	}
	.cmdk-row--disabled.cmdk-row--selected {
		background: transparent;
	}
	.cmdk-row :global(.cmdk-row-icon) {
		flex: 0 0 auto;
		color: var(--text-3);
	}
	.cmdk-row--selected :global(.cmdk-row-icon) {
		color: var(--interactive-active-fg);
	}

	.cmdk-row-text {
		overflow-wrap: anywhere;
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		min-width: 0;
		flex: 1 1 auto;
	}
	.cmdk-row-name {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.cmdk-row-title {
		display: flex;
		min-width: 0;
		align-items: center;
		gap: var(--space-2);
		color: var(--text-strong);
		font-size: var(--text-md);
	}
	.cmdk-row :global(.cmdk-row-external) {
		color: var(--text-3);
	}
	.cmdk-row-desc {
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.cmdk-row :global(.cmdk-row-recent) {
		flex: 0 0 auto;
		color: var(--interactive-active-fg);
		fill: var(--interactive-active-fg);
	}

	.cmdk-foot {
		flex-wrap: wrap;
		display: flex;
		justify-content: flex-end;
		gap: var(--space-3);
		padding: var(--space-2) var(--space-4);
		border-top: 1px solid var(--border-subtle);
		background: var(--surface-card);
		font-size: var(--text-xs);
		color: var(--text-3);
	}
	.cmdk-foot-keys {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
	}
	.cmdk-kbd {
		display: inline-flex;
		align-items: center;
		font-family: var(--font-machine);
		font-size: var(--text-xs);
		padding: var(--hairline) var(--space-1);
		border: 1px solid var(--border-default);
		border-radius: var(--r-tol);
		background: var(--surface-2);
		color: var(--text-2);
	}
	:global(.cmdk-close) {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		flex-shrink: 0;
		width: var(--control-h);
		height: var(--control-h);
		color: var(--text-2);
		border: var(--hairline) solid var(--border-default);
		border-radius: var(--r-tol);
		background: var(--surface-2);
		cursor: pointer;
	}
	.cmdk-empty-hint {
		flex-basis: 100%;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	@media (pointer: coarse) {
		:global(.cmdk-close) {
			min-height: calc(var(--control-h-lg) + var(--space-1));
			min-width: calc(var(--control-h-lg) + var(--space-1));
		}
	}
</style>
