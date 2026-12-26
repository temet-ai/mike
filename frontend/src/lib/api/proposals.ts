import { sendJson } from './sendJson';
import type { AcceptChances, ListOrder } from '$lib/suggestedOrder';

/**
 * Client for the Proposals page: lessons mike placed as a rule or an agent statement, which mike
 * never writes on its own, and the user's decision on each. Wire shapes follow
 * crates/mike-features/src/api/proposals.rs.
 */

export type ProposalPlacement = 'rule' | 'agent';
export type ProposalDecision = 'accepted' | 'declined';

export interface ProposalProject {
	project_uuid: string;
	project_path: string;
	display_name: string;
	proposals: number;
	undecided: number;
}

export interface ProposalProjectsResponse {
	projects: ProposalProject[];
	undecided: number;
}

export interface Proposal {
	lesson_id: number;
	placement: ProposalPlacement;
	kind: string;
	stage: string;
	text: string;
	topic: string | null;
	covered_by: string | null;
	reason: string | null;
	agent_name: string | null;
	user_prompt: string | null;
	created_at: string;
	placed_at: string | null;
	decision: ProposalDecision | null;
	decided_at: string | null;
}

export interface ProposalsResponse {
	project: string;
	proposals: Proposal[];
	suggested_accept?: AcceptChances;
}

export function getProposalProjects(): Promise<ProposalProjectsResponse> {
	return sendJson('GET', '/api/proposals/projects');
}

export function getProposals(
	projectUuid: string,
	order: ListOrder = 'default'
): Promise<ProposalsResponse> {
	const sort = order === 'suggested' ? '&sort=suggested' : '';
	return sendJson('GET', `/api/proposals?project=${encodeURIComponent(projectUuid)}${sort}`);
}

export type DeclineReason = 'duplicate' | 'wrong_home' | 'wording' | 'not_useful';

/** Only a declined proposal can carry a reason. The API does not give it back later. */
export function decideProposal(
	lessonId: number,
	decision: 'accept' | 'decline' | 'clear',
	reason?: DeclineReason
): Promise<unknown> {
	const said = decision === 'decline' && reason !== undefined ? { decision, reason } : { decision };
	return sendJson('POST', `/api/proposals/${lessonId}/decision`, said);
}
