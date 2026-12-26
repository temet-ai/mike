import type { ProjectMergeSuggestions } from '$lib/api';
import { sendJson } from './sendJson';

/**
 * Lists the possible duplicates with the pairs that are kept back for a blind check. That ends the hold
 * on all of them, in every project, before the answer is made: also when this request then fails.
 */
export function showHeldProjectPairs(): Promise<ProjectMergeSuggestions> {
	return sendJson('GET', '/api/projects/merge-suggestions?include_held=true');
}
