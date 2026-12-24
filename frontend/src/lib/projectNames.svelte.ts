import { listProjects } from '$lib/api';
import { onApiCacheUpdate } from '$lib/stores/cache/apiCache.svelte';

/** What the project list says about one project. A row of `GET /api/projects` has all of it. */
export interface ProjectFacts {
	/** A folder, or a key when the project is not one folder: `mike:<uuid>`, `machine:<uuid>`. */
	project_path: string;
	custom_name?: string | null;
	display_name?: string | null;
	root_path?: string | null;
	machine_name?: string | null;
	this_machine?: boolean;
}

/** A project as a page has it: its path, or a row that carries the path. */
export type ProjectRef = string | ProjectFacts | null | undefined;

export const NO_PROJECT = 'No project';
export const NO_PROJECT_PATH = '(no project)';
const UNNAMED = 'Unnamed project';
const NOT_LOADED = '…';
const KEY_RE = /^(mike|machine):/;
const ASK_AGAIN_MS = 30_000;

function nameOf(project: ProjectFacts, loaded: boolean): string {
	const path = project.project_path;
	const custom = project.custom_name?.trim();
	if (custom) return custom;
	if (path.startsWith('machine:')) {
		if (project.this_machine) return 'This machine';
		const machine = project.machine_name?.trim();
		if (machine) return machine;
	}
	const display = project.display_name?.trim();
	if (display && display !== path && !KEY_RE.test(display)) return display;
	if (KEY_RE.test(path)) return loaded ? UNNAMED : NOT_LOADED;
	return path.split('/').filter(Boolean).at(-1) ?? path;
}

function placeOf(project: ProjectFacts): string | null {
	if (!KEY_RE.test(project.project_path)) return project.project_path;
	const folder = project.root_path?.trim();
	if (!folder) return null;
	const machine = project.machine_name?.trim();
	return machine ? `${folder} on ${machine}` : folder;
}

/**
 * The names of projects, for every page. Routes send a project's path, which is a key such as
 * `mike:<uuid>` when the project is matched by its repositories or its contents; this looks the
 * path up in the project list, loaded once on first use and again when a path is not in it.
 */
class ProjectNames {
	#byPath = $state.raw<ReadonlyMap<string, ProjectFacts> | null>(null);
	#askedAt: number | null = null;
	#unsubscribe: (() => void) | null = null;

	readonly #timesUsed = $derived.by(() => {
		// eslint-disable-next-line svelte/prefer-svelte-reactivity -- built and returned inside the derived, never mutated after
		const times = new Map<string, number>();
		for (const project of this.#byPath?.values() ?? []) {
			const name = nameOf(project, true);
			times.set(name, (times.get(name) ?? 0) + 1);
		}
		return times;
	});

	/** The name alone. Use `label` unless the project's place is beside it. */
	name(project: ProjectRef): string {
		const facts = this.#facts(project);
		return facts === null ? NO_PROJECT : nameOf(facts, this.#byPath !== null);
	}

	/** The name, with the project's place after it when another project has the same name. */
	label(project: ProjectRef): string {
		const apart = this.apart(project);
		return apart === null ? this.name(project) : `${this.name(project)} (${apart})`;
	}

	/** What tells the project from another with the same name; null when no other has it. */
	apart(project: ProjectRef): string | null {
		const facts = this.#facts(project);
		if (facts === null) return null;
		const itself = this.#byPath?.has(facts.project_path) ? 1 : 0;
		const times = this.#timesUsed.get(nameOf(facts, this.#byPath !== null)) ?? 0;
		return times > itself ? (placeOf(facts) ?? 'no folder') : null;
	}

	/** Where the project is: its folder, with the machine when the path does not say it. */
	place(project: ProjectRef): string | null {
		const facts = this.#facts(project);
		return facts === null ? null : placeOf(facts);
	}

	/** Whether the project's path is a folder, and not the key of one matched another way. */
	isFolder(project: ProjectRef): boolean {
		const facts = this.#facts(project);
		return facts !== null && !KEY_RE.test(facts.project_path);
	}

	/** Whether a search finds the project: by its name, its place or its path. */
	matches(project: ProjectRef, query: string): boolean {
		const needle = query.trim().toLowerCase();
		if (needle === '') return true;
		const facts = this.#facts(project);
		if (facts === null) return NO_PROJECT.toLowerCase().includes(needle);
		return [this.name(facts), placeOf(facts) ?? '', facts.project_path].some((text) =>
			text.toLowerCase().includes(needle)
		);
	}

	/** By name, then by path, so two projects with one name keep their order; no project is last. */
	readonly compare = (a: ProjectRef, b: ProjectRef): number => {
		const [first, second] = [this.#facts(a), this.#facts(b)];
		if (first === null || second === null) {
			return Number(first === null) - Number(second === null);
		}
		return (
			this.name(first).localeCompare(this.name(second), undefined, { sensitivity: 'base' }) ||
			first.project_path.localeCompare(second.project_path)
		);
	};

	/** Takes the project list as it is now. */
	learn(rows: readonly ProjectFacts[]): void {
		this.#askedAt = Date.now();
		this.#byPath = new Map(rows.map((row) => [row.project_path, row]));
	}

	/** Reads the project list again; for after a project is renamed, merged or made. */
	async refresh(): Promise<void> {
		this.#askedAt = Date.now();
		this.#unsubscribe ??= onApiCacheUpdate('/api/projects', (rows) =>
			this.learn(rows as ProjectFacts[])
		);
		try {
			this.learn(await listProjects());
		} catch {
			this.#byPath ??= new Map();
		}
	}

	reset(): void {
		this.#unsubscribe?.();
		this.#unsubscribe = null;
		this.#askedAt = null;
		this.#byPath = null;
	}

	#facts(project: ProjectRef): ProjectFacts | null {
		const path = typeof project === 'string' ? project : project?.project_path;
		if (!path || path === NO_PROJECT_PATH) return null;
		const known = this.#byPath?.get(path);
		if (known === undefined) this.#ask();
		const own = typeof project === 'string' ? { project_path: path } : project!;
		return { ...known, ...own, display_name: known?.display_name ?? own.display_name ?? null };
	}

	#ask(): void {
		if (this.#askedAt !== null && Date.now() - this.#askedAt < ASK_AGAIN_MS) return;
		this.#askedAt = Date.now();
		// A name is read while a page renders, when no state may change.
		queueMicrotask(() => void this.refresh());
	}
}

export const projectNames = new ProjectNames();
