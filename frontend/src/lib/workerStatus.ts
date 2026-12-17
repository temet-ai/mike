import type { Component } from 'svelte';
import {
	Activity,
	Archive,
	CircleDotDashed,
	CircleOff,
	CirclePause,
	CircleSlash,
	CircleX,
	History,
	Moon,
	ServerOff,
	Unplug,
	UserX
} from '@lucide/svelte';
import type { RoleStatus, WorkerStatus } from '$lib/api/scheduledJobs';
import type { StatusMarkTone } from '$lib/components/ui/status-mark';
import type { WorkerRecordStatus } from '$lib/types';

/** One worker or role status as a StatusMark draws it, with the words for its tooltip. */
export interface WorkerMark {
	status: RoleStatus | WorkerStatus | WorkerRecordStatus;
	icon: Component;
	word: string;
	tone: StatusMarkTone;
	tip: string;
}

interface Look {
	icon: Component;
	word: string;
	tone: StatusMarkTone;
	tip: string;
}

/*
 * The cells that hold a mark reserve the longest fixed label ("not started: no checkout", 24
 * characters) in the mark's own font: min-inline-size: calc(24ch + 12px + var(--space-1)), with the
 * cell set in --font-mono at --text-sm. A mark that appears or changes on a poll then moves nothing.
 */

/** Statuses that need no look: the job panel folds them into the job mark's tooltip. */
const HEALTHY: readonly WorkerMark['status'][] = ['running', 'quiet_on_schedule', 'idle'];

/** True for a mark whose status needs no look. */
export function isHealthy(mark: WorkerMark): boolean {
	return HEALTHY.includes(mark.status);
}

const ROLE_LOOK: Record<RoleStatus, Look> = {
	lease_expired: {
		icon: Unplug,
		word: 'lease expired',
		tone: 'warning',
		tip: 'The recorded lease has expired. A live worker loop does not establish current ownership.'
	},
	quota_wait: {
		icon: CirclePause,
		word: 'waiting for quota',
		tone: 'info',
		tip: 'The worker is alive but its provider quota currently prevents work.'
	},
	not_admitted: {
		icon: CircleSlash,
		word: 'not admitted',
		tone: 'warning',
		tip: 'The recorded worker declined this role. Its loop heartbeat does not show useful work.'
	},
	running: {
		icon: Activity,
		word: 'running',
		tone: 'success',
		tip: 'The machine that holds the role is up and its worker reports in.'
	},
	quiet_on_schedule: {
		icon: Moon,
		word: 'quiet on schedule',
		tone: 'quiet',
		tip: 'Its worker is up and waits for its next window.'
	},
	off: {
		icon: CircleOff,
		word: 'off',
		tone: 'quiet',
		tip: 'Its worker is switched off on every machine that could hold the role.'
	},
	stopped: {
		icon: Unplug,
		word: 'stopped',
		tone: 'danger',
		tip: 'The machine that holds the role is up, but its worker has stopped reporting: the loop hung or crashed, or has not started since the last restart.'
	},
	holder_down: {
		icon: ServerOff,
		word: 'machine down',
		tone: 'danger',
		tip: 'The machine that holds the role is down.'
	},
	build_predates_state: {
		icon: History,
		word: 'older build',
		tone: 'info',
		tip: 'The machine that holds the role runs a mike build that does not report its workers. Deploy it to see how the worker stands.'
	},
	retired: {
		icon: Archive,
		word: 'retired',
		tone: 'warning',
		tip: 'No running mike build knows this role any more; an older build still holds it.'
	},
	held_by_nobody: {
		icon: UserX,
		word: 'nobody holds it',
		tone: 'warning',
		tip: 'No machine holds the role, so its work runs nowhere.'
	}
};

const WORKER_LOOK: Record<WorkerStatus | WorkerRecordStatus, Look> = {
	running: {
		icon: Activity,
		word: 'running',
		tone: 'success',
		tip: 'Its worker on this machine is running a pass.'
	},
	idle: {
		icon: CirclePause,
		word: 'idle',
		tone: 'quiet',
		tip: 'Its worker on this machine waits for its next pass.'
	},
	declined: {
		icon: CircleSlash,
		word: 'not started',
		tone: 'info',
		tip: 'Its worker on this machine declined to start.'
	},
	off: {
		icon: CircleOff,
		word: 'off',
		tone: 'quiet',
		tip: 'Its worker on this machine is switched off.'
	},
	failing: {
		icon: CircleX,
		word: 'failing',
		tone: 'danger',
		tip: 'The last pass of its worker on this machine failed.'
	},
	not_admitted: {
		icon: CirclePause,
		word: 'not its turn',
		tone: 'quiet',
		tip: 'This machine may not do this work now.'
	},
	not_started: {
		icon: CircleDotDashed,
		word: 'not started',
		tone: 'info',
		tip: 'Its worker on this machine has not reported since this mike started.'
	}
};

const REASON_WORDS: Record<string, string> = {
	no_checkout: 'no checkout',
	script_dir_missing: 'no scripts',
	disabled_setting: 'turned off in settings',
	toggle_off: 'switched off'
};

/** A skip reason such as no_checkout in plain words. */
export function reasonWords(reason: string): string {
	return REASON_WORDS[reason] ?? reason.replace(/_/g, ' ');
}

/** A leased role's status as a mark; null for a status this build does not know. */
export function roleMark(status: RoleStatus | null): WorkerMark | null {
	const look = status === null ? undefined : ROLE_LOOK[status];
	return look && status !== null ? { status, ...look } : null;
}

/** An unleased worker's status on this machine as a mark, with its reason in the words. */
export function workerMark(
	status: WorkerStatus | WorkerRecordStatus | null,
	reason: string | null
): WorkerMark | null {
	const look = status === null ? undefined : WORKER_LOOK[status];
	if (!look || status === null) return null;
	const plain = reason ? reasonWords(reason) : null;
	if (status === 'declined' && plain) {
		return {
			status,
			...look,
			word: `not started: ${plain}`,
			tip: `Its worker on this machine declined to start: ${plain}.`
		};
	}
	if (status === 'off' && plain) {
		return { status, ...look, tip: `Its worker on this machine is off: ${plain}.` };
	}
	if (status === 'not_admitted' && plain) {
		return { status, ...look, tip: `This machine may not do this work now: ${plain}.` };
	}
	if (status === 'failing' && plain) {
		return {
			status,
			...look,
			tip: `The last pass of its worker on this machine failed: ${plain}.`
		};
	}
	return { status, ...look };
}
