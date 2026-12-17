import type { ActorWork } from '$lib/api/capabilities';

/** An actor with nothing queued and no calls; a fixture names only what differs. */
export function actorWork(actor: string, figures: Partial<ActorWork> = {}): ActorWork {
	return {
		actor,
		ready: 0,
		running: 0,
		refused: 0,
		waiting: 0,
		scheduled: 0,
		left_out: 0,
		off: 0,
		failed: 0,
		oldest_ready_secs: null,
		oldest_held_secs: null,
		most_attempts: null,
		completed: 0,
		useful: 0,
		last_useful_at: null,
		p50_secs: null,
		p95_secs: null,
		p99_secs: null,
		calls: 0,
		refused_calls: 0,
		repeated_calls: 0,
		cost_usd: null,
		calls_without_price: 0,
		cost_per_useful_usd: null,
		detail: null,
		problems: [],
		...figures
	};
}

/** In the server's order; only `fleet_steerer` is over a limit. */
export const ACTOR_WORK: ActorWork[] = [
	actorWork('turn_judge', {
		ready: 2,
		oldest_ready_secs: 744.2,
		running: 1,
		refused: 3,
		waiting: 4,
		oldest_held_secs: 1260.8,
		scheduled: 17,
		left_out: 1184,
		failed: 6,
		most_attempts: 2,
		completed: 298,
		useful: 291,
		p50_secs: 6.1,
		p95_secs: 42.4,
		p99_secs: 88.3,
		calls: 328,
		refused_calls: 3,
		repeated_calls: 30,
		cost_usd: 1.42
	}),
	actorWork('session_judge', {
		scheduled: 8,
		left_out: 41,
		off: 2269,
		completed: 12,
		useful: 12,
		p50_secs: 14.8,
		p95_secs: 71.6,
		p99_secs: 71.6,
		calls: 13
	}),
	actorWork('judge_effect', {
		scheduled: 264,
		left_out: 93,
		completed: 51,
		useful: 19,
		p95_secs: 3.2,
		calls: 51
	}),
	actorWork('steering_intake', {
		running: 1,
		left_out: 307,
		completed: 1046,
		useful: 388,
		p95_secs: 1.4,
		calls: 0
	}),
	actorWork('fleet_steerer', {
		ready: 1,
		oldest_ready_secs: 95.5,
		waiting: 26,
		oldest_held_secs: 54_120.3,
		left_out: 12,
		failed: 2,
		most_attempts: 5,
		completed: 74,
		useful: 9,
		p95_secs: 128.9,
		calls: 412,
		repeated_calls: 187,
		cost_usd: 2.07,
		problems: ['held_too_long', 'repeats_calls']
	}),
	actorWork('steering_delivery', {
		waiting: 2,
		oldest_held_secs: 310.1,
		left_out: 58,
		completed: 143,
		useful: 120,
		p95_secs: 0.8
	}),
	actorWork('turn_guard_label', {
		scheduled: 5,
		left_out: 621,
		completed: 87,
		useful: 87,
		p95_secs: 9.7,
		calls: 90,
		repeated_calls: 2
	}),
	actorWork('reply_label', {
		ready: 11,
		oldest_ready_secs: 402.7,
		running: 2,
		left_out: 208,
		failed: 1,
		completed: 230,
		useful: 226,
		p95_secs: 11.3,
		calls: 236,
		repeated_calls: 4
	}),
	actorWork('lesson_proposer', {
		scheduled: 31,
		left_out: 1902,
		completed: 22,
		useful: 5,
		p95_secs: 96.2,
		calls: 27
	}),
	actorWork('roster_side_call', {
		running: 1,
		refused: 1,
		oldest_held_secs: 48.4,
		scheduled: 14,
		left_out: 77,
		completed: 512,
		useful: 340,
		p95_secs: 5.5,
		calls: 519,
		repeated_calls: 21
	}),
	actorWork('supply_verdict', {
		ready: null,
		running: null,
		refused: null,
		waiting: null,
		scheduled: null,
		left_out: null,
		off: null,
		failed: null,
		completed: 268,
		useful: 254,
		p95_secs: 18.6,
		calls: 274,
		repeated_calls: 6
	}),
	actorWork('knowledge_catalog', {
		scheduled: 63,
		off: 18,
		completed: 63,
		useful: 4,
		p95_secs: 2.9
	})
];
