import { ApiError } from '$lib/api';
import type { ActorWork } from '$lib/api/capabilities';
import type { LaunchedFor, SessionLauncher } from '$lib/types';

/**
 * Read-only clients for mike's state routes (crates/mike/src/api/state_routes/). The Rust
 * answers are the source of truth for every field here.
 */

async function getJson<T>(path: string): Promise<T> {
	const res = await fetch(path, { headers: { accept: 'application/json' } });
	if (!res.ok) {
		throw new ApiError(`GET ${path} failed: ${res.status} ${res.statusText}`, res.status, path);
	}
	return (await res.json()) as T;
}

// ---- GET /api/sessions/{id}/state ----

export type SessionLifecycle = 'active' | 'open' | 'idle' | 'ended';
export type ContextCause = 'first' | 'compacted' | 'cleared';
export type BlockCarrier = 'proxy' | 'client' | 'context' | 'missed';

export interface SessionFacts {
	id: number;
	session_uuid: string;
	kind: string | null;
	kind_rule: string | null;
	launcher: SessionLauncher | null;
	launcher_rule: string | null;
	launched_for: LaunchedFor | null;
	seat_role: string | null;
	client: string | null;
	client_version: string | null;
	model: string | null;
	permission_mode: string | null;
	context_window: number | null;
	parent_session_id: number | null;
	parent_session_uuid: string | null;
	first_seen: string;
	last_seen: string;
}

export interface SessionPlace {
	machine_uuid: string | null;
	machine_name: string | null;
	location_uuid: string | null;
	root_path: string | null;
	project_id: number | null;
	project_uuid: string | null;
	project_resolution: string | null;
}

export interface SessionLifecycleFacts {
	lifecycle: SessionLifecycle;
	last_active_at: string | null;
	ended_at: string | null;
	ended_reason: string | null;
}

export interface SessionContextFacts {
	id: number;
	began_at: string;
	cause: ContextCause | string;
}

export interface HeldBlock {
	source: string;
	carrier: BlockCarrier | string;
	blocks: number;
	repeats: number;
}

export interface HeldLesson {
	lesson_id: number;
	topic: string | null;
	revision: number | null;
	route: string;
	held_at: string;
}

export interface Counted {
	name: string;
	count: number;
}

export interface LastJudged {
	judge: string;
	at: string;
	operator_turn_id: number | null;
}

export interface SessionHoldings {
	blocks: HeldBlock[];
	lessons: HeldLesson[];
	lessons_decided_in_context: number;
	client_stages: string[];
	memos: Counted[];
}

export interface SessionActorFacts {
	calls_24h: number;
	daily_call_cap: number;
	calls_by_actor_24h: Counted[];
	steers_24h: number;
	last_judged: LastJudged[];
}

export interface SessionState {
	session: SessionFacts;
	place: SessionPlace | null;
	lifecycle: SessionLifecycleFacts;
	context: SessionContextFacts | null;
	/** Newest first, as the route sends them. */
	contexts: SessionContextFacts[];
	holds: SessionHoldings;
	actors: SessionActorFacts;
}

export function getSessionState(sessionId: string): Promise<SessionState> {
	return getJson<SessionState>(`/api/sessions/${encodeURIComponent(sessionId)}/state`);
}

// ---- GET /api/machines ----

export interface MachineCapability {
	ok: boolean;
	detail: string | null;
	checked_at: string;
	since: string;
}

export type UpBasis = 'heartbeat' | 'down' | string;

export interface MachineNow {
	machine_uuid: string;
	name: string;
	name_source: string;
	host_name: string | null;
	version: number;
	boot_id: number | null;
	build_sha: string | null;
	build_version: string | null;
	started_at: string | null;
	heartbeat_at: string | null;
	heartbeat_age_secs: number | null;
	up: boolean;
	up_basis: UpBasis;
	caps_known: boolean;
	capabilities: Record<string, MachineCapability>;
	roles: string[];
	sidecar_version: string | null;
	sidecar_seen_at: string | null;
	sidecar_up: boolean;
	build_committed_at: string | null;
	behind: boolean;
	newest_build_sha: string | null;
}

export function listMachines(): Promise<MachineNow[]> {
	return getJson<MachineNow[]>('/api/machines');
}

// ---- GET /api/mike/state ----

export type FactState = 'active' | 'degraded' | 'inert' | 'off';

export interface Fact {
	id: string;
	label: string;
	state: FactState;
	affects_sessions: boolean;
	known: boolean;
	detail: string;
	fix: string;
	observed_at: string;
}

export interface FlaggedRole {
	role: string;
	status: string;
	holder_machine: string | null;
	skip_detail: string | null;
}

export interface RolesSummary {
	known: boolean;
	read_at: string | null;
	/** Null while the roles are not known. */
	counts: Record<string, number> | null;
	flagged: FlaggedRole[] | null;
}

export interface MikeState {
	status: string;
	alerts: Fact[];
	notices: Fact[];
	read_at: string | null;
	/** The remaining sections are read by other pages; the banner needs only the facts above. */
	machines: unknown[];
	/** Null when the last read is over two minutes old. */
	roles: unknown[] | null;
	roles_known: boolean;
	roles_read_at: string | null;
	/** Null while the figures are not known. */
	work: ActorWork[] | null;
	work_known: boolean;
	work_read_at: string | null;
	state: { roles?: RolesSummary };
}

export function getMikeState(): Promise<MikeState> {
	return getJson<MikeState>('/api/mike/state');
}

// ---- GET /api/projects/{selector}/state ----

export type CheckKind = 'test' | 'build' | 'lint';
export type CheckSetter = 'operator' | 'fleet';
export type InstructionKind = 'claude_md' | 'agents_md' | 'rule' | 'agent' | 'skill';

export interface CheckCommand {
	command: string;
	set_by: CheckSetter;
}

export interface ProjectChecks {
	test: CheckCommand | null;
	build: CheckCommand | null;
	lint: CheckCommand | null;
}

export interface InstructionFile {
	rel_path: string;
	kind: InstructionKind;
	sha256: string;
	bytes: number;
}

export interface LocationState {
	location_uuid: string;
	machine_uuid: string;
	machine_name: string;
	root_path: string;
	parent_location_uuid: string | null;
	gone_at: string | null;
	holds_projects: boolean;
	default_branch: string | null;
	instruction_files: InstructionFile[];
}

export interface ProjectStateCore {
	id: number;
	project_uuid: string;
	name: string;
	project_path: string;
	pinned: boolean;
	ttl_seconds: number | null;
	locations: LocationState[];
	checks: ProjectChecks;
}

export interface LocationSessions {
	location_uuid: string;
	sessions: number;
	live_sessions: number;
}

export interface BreakdownRow {
	bucket: 'located' | 'unresolved' | 'operator' | string;
	reason: string;
	sessions: number;
}

export interface MachineBreakdown {
	machine_uuid: string;
	machine_name: string;
	rows: BreakdownRow[];
}

export interface ProjectState {
	project: ProjectStateCore;
	sessions_by_location: LocationSessions[];
	window_days: number;
	placement_by_machine: MachineBreakdown[];
}

export function getProjectState(selector: string): Promise<ProjectState> {
	return getJson<ProjectState>(`/api/projects/${encodeURIComponent(selector)}/state`);
}
