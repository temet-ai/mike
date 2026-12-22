import type { ProjectErrorBody, ProjectSummary, ProjectWithCounts } from './types';

export class ProjectApiError extends Error {
	constructor(
		message: string,
		readonly status: number,
		readonly code: string
	) {
		super(message);
		this.name = 'ProjectApiError';
	}
}

async function getJson<T>(path: string): Promise<T> {
	const res = await fetch(path, { headers: { accept: 'application/json' } });
	if (!res.ok) {
		let code = 'unknown';
		let message = `GET ${path} failed: ${res.status} ${res.statusText}`;
		try {
			const body = (await res.json()) as Partial<ProjectErrorBody>;
			if (typeof body.error === 'string' && body.error.length > 0) code = body.error;
			if (typeof body.message === 'string' && body.message.length > 0) message = body.message;
		} catch {
			// Non-JSON errors retain the HTTP status and request path above.
		}
		throw new ProjectApiError(message, res.status, code);
	}
	return (await res.json()) as T;
}

export function getProjects(): Promise<ProjectSummary[]> {
	return getJson<ProjectSummary[]>('/api/projects');
}

export function getProjectsWithCounts(): Promise<ProjectWithCounts[]> {
	return getJson<ProjectWithCounts[]>('/api/projects?counts=true');
}

/** One project by any selector: its uuid (what links carry), a path, or a `mike:<uuid>` token. */
export function getProject(selector: string): Promise<ProjectWithCounts> {
	return getJson<ProjectWithCounts>(`/api/projects/by-path/${encodeURIComponent(selector)}`);
}
