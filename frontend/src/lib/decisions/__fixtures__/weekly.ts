import type { AnswererWeek, LabelWriter, PointScore } from '$lib/api/decisions';

/**
 * Real figures, read from the capture database on 25 December 2026. Nothing here is made up:
 * the additions a story needs are in `calibration.ts`, each named MADE_UP.
 */
export const WEEKS: string[] = [
	'2026-11-02',
	'2026-11-09',
	'2026-11-16',
	'2026-11-23',
	'2026-11-30',
	'2026-12-07',
	'2026-12-14',
	'2026-12-21'
];

/** Week in WEEKS, calls, median ms, then checked, checked right, labelled, labelled right, writers. */
type WeekRow = [
	week: number,
	calls: number,
	median: number | null,
	labels?: [checked: number, checkedRight: number, labelled: number, labelledRight: number],
	writers?: Partial<Record<LabelWriter, number>>
];

const WEEKLY: Record<string, Record<string, WeekRow[]>> = {
	blocked_dialog: {
		jev: [
			[1, 2, 493, [2, 2, 2, 2], { claude: 2 }],
			[2, 42, 774.5],
			[3, 20, 744.5],
			[4, 32, 735],
			[5, 56, 512.5],
			[6, 22, 616.5],
			[7, 18, 376]
		]
	},
	change_author: {
		jev: [
			[1, 841, 480, [50, 50, 50, 50], { claude: 50 }],
			[2, 5229, 484],
			[3, 19086, 478],
			[4, 3164, 487],
			[5, 23732, 462],
			[6, 15155, 337],
			[7, 13349, 335]
		]
	},
	code_finding_keep: {
		jev: [
			[3, 7, 463],
			[4, 8, 522],
			[5, 19, 496],
			[6, 6, 406.5],
			[7, 1, 346]
		]
	},
	commit_message: {
		jev: [
			[1, 4, 473.5, [3, 3, 4, 3], { mixed: 1, claude: 3 }],
			[2, 79, 494],
			[4, 19, 498],
			[5, 356, 485.5],
			[6, 9, 330],
			[7, 1, 326]
		]
	},
	correction_classifier: {
		jev: [
			[1, 247, 492, [40, 34, 40, 34], { claude: 40 }],
			[2, 1739, 495, [10, 8, 10, 8], { claude: 10 }],
			[3, 1459, 492],
			[4, 1277, 496],
			[5, 2142, 480],
			[6, 819, 352],
			[7, 1200, 334]
		]
	},
	criteria_contract: {
		jev: [
			[1, 300, 487, [11, 11, 11, 11], { claude: 11 }],
			[2, 2218, 490, [39, 39, 39, 39], { claude: 39 }],
			[4, 1346, 484],
			[5, 4788, 485],
			[6, 408, 336],
			[7, 150, 340.5]
		]
	},
	criteria_source: {
		jev: [
			[1, 41, 510, [33, 8, 33, 8], { claude: 33 }],
			[2, 88, 495.5, [12, 0, 12, 0], { claude: 12 }],
			[4, 2, 544],
			[5, 19, 506],
			[6, 48, 358.5],
			[7, 38, 356]
		]
	},
	diagnostic_phrase: {
		jev: [
			[1, 35, 482, [31, 20, 31, 20], { claude: 31 }],
			[2, 228, 490, [1, 1, 1, 1], { claude: 1 }],
			[3, 230, 479],
			[4, 512, 489],
			[5, 308, 491.5],
			[6, 224, 397],
			[7, 321, 374]
		]
	},
	directive: {
		jev: [
			[1, 59, 508, [50, 1, 50, 1], { claude: 50 }],
			[2, 19, 493],
			[3, 210, 475],
			[4, 374, 498],
			[5, 385, 493],
			[6, 192, 438.5],
			[7, 4, 367]
		]
	},
	docs_agent: {
		jev: [[1, 1, 781, [1, 1, 1, 1], { claude: 1 }]]
	},
	ended_on: {
		jev: [
			[1, 203, 487, [29, 29, 154, 112], { mixed: 137, claude: 29 }],
			[2, 1311, 489, [21, 21, 21, 21], { claude: 21 }],
			[4, 1253, 486],
			[5, 3869, 488],
			[6, 1421, 336],
			[7, 649, 338]
		]
	},
	fleet_commit_message: {
		jev: [
			[1, 55, 497, [50, 50, 50, 50], { claude: 50 }],
			[2, 132, 509],
			[3, 173, 505],
			[7, 14, 380]
		]
	},
	fleet_effort: {
		jev: [
			[1, 254, 492.5, [50, 49, 50, 49], { claude: 50 }],
			[2, 446, 499],
			[3, 1044, 500.5],
			[7, 78, 392]
		]
	},
	fleet_stop_check: {
		jev: [
			[1, 104, 491, [62, 50, 62, 50], { claude: 50, session: 12 }],
			[2, 142, 495.5, [139, 72, 139, 72], { session: 139 }],
			[3, 26, 487, [26, 15, 26, 15], { session: 26 }],
			[7, 14, 467.5, [1, 0, 1, 0], { session: 1 }]
		]
	},
	fleet_triage: {
		jev: [
			[1, 1, 458, [1, 1, 1, 1], { claude: 1 }],
			[2, 20, 502.5],
			[3, 22, 479.5]
		]
	},
	label_prelabel: {
		jev: [
			[1, 4, 474.5, [4, 2, 4, 2], { claude: 1, operator: 3 }],
			[2, 6, 488.5, [5, 1, 5, 1], { operator: 5 }],
			[4, 2, 1865, [2, 0, 2, 0], { operator: 2 }],
			[7, 3, 328]
		]
	},
	leaf_judge: {
		jev: [
			[1, 87, 477, [83, 42, 83, 42], { claude: 27, session: 56 }],
			[2, 80, 491, [35, 31, 35, 31], { session: 35 }],
			[3, 67, 501, [36, 35, 36, 35], { session: 36 }],
			[7, 8, 385]
		]
	},
	lesson_audience: {
		jev: [
			[5, 70, 394],
			[6, 195, 387],
			[7, 90, 339.5]
		]
	},
	lesson_relate: {
		jev: [
			[1, 29, 488],
			[2, 345, 488],
			[3, 633, 487],
			[4, 217, 488],
			[5, 618, 460],
			[6, 318, 318.5],
			[7, 148, 347]
		]
	},
	lesson_relation: {
		jev: [
			[1, 24, 476, [21, 18, 21, 18], { claude: 21 }],
			[2, 43, 457],
			[3, 114, 476],
			[4, 39, 475],
			[5, 558, 318.5],
			[6, 719, 318],
			[7, 431, 315]
		]
	},
	lesson_shape: {
		jev: [
			[2, 1, 499, [1, 1, 1, 1], { operator: 1 }],
			[3, 1, 480, [1, 1, 1, 1], { operator: 1 }]
		]
	},
	lesson_supply: {
		jev: [
			[1, 23, 511, [6, 6, 16, 11], { mixed: 10, claude: 6 }],
			[2, 60, 505, [0, 0, 1, 0], { mixed: 1 }],
			[3, 1545, 484, [0, 0, 88, 72], { mixed: 88 }],
			[4, 4498, 492, [0, 0, 336, 316], { mixed: 336 }],
			[5, 3147, 490, [0, 0, 260, 166], { mixed: 264 }],
			[6, 717, 429],
			[7, 552, 361]
		]
	},
	log_group: {
		jev: [
			[1, 3284, 476, [50, 50, 50, 50], { claude: 50 }],
			[2, 4761, 474],
			[3, 1254, 472],
			[4, 2689, 476],
			[5, 660, 477]
		]
	},
	mail_reply_link: {
		jev: [
			[1, 39, 503, [35, 32, 35, 32], { claude: 18, session: 17 }],
			[2, 411, 493, [186, 184, 186, 184], { claude: 5, session: 181 }],
			[3, 383, 491, [29, 28, 29, 28], { session: 29 }],
			[4, 117, 488, [27, 27, 27, 27], { session: 27 }],
			[5, 71, 475, [4, 2, 4, 2], { session: 4 }],
			[6, 44, 413.5],
			[7, 156, 353.5]
		]
	},
	needs_operator: {
		jev: [
			[2, 6, 459.5],
			[3, 9, 500]
		]
	},
	note_gate: {
		jev: [
			[2, 1, 482],
			[5, 7, 491],
			[6, 1, 329],
			[7, 3, 334]
		]
	},
	probe_session: {
		jev: [
			[1, 9, 498, [9, 9, 9, 9], { claude: 2, operator: 9 }],
			[2, 143, 496, [85, 80, 85, 80], { claude: 1, operator: 85 }],
			[3, 103, 513, [76, 72, 76, 72], { operator: 76 }],
			[4, 359, 500, [331, 330, 331, 330], { operator: 331 }],
			[5, 255, 486, [57, 57, 57, 57], { operator: 57 }],
			[6, 27, 384],
			[7, 51, 374]
		]
	},
	problem_solver: {
		jev: [
			[1, 13, 484, [13, 13, 13, 13], { session: 13 }],
			[2, 21, 466, [21, 21, 21, 21], { session: 21 }],
			[3, 14, 488, [14, 14, 14, 14], { session: 14 }]
		]
	},
	prod_detect: {
		jev: [
			[1, 307, 483, [146, 146, 146, 146], { code: 112, claude: 34 }],
			[2, 1164, 487, [542, 527, 542, 527], { code: 528, claude: 16 }],
			[3, 496, 498, [349, 342, 349, 342], { code: 349 }],
			[4, 434, 484, [278, 273, 278, 273], { code: 278 }],
			[5, 1340, 462, [212, 211, 212, 211], { code: 212 }],
			[6, 816, 319],
			[7, 270, 352.5]
		]
	},
	project_merge: {
		jev: [
			[1, 36, 482.5, [36, 28, 36, 28], { claude: 36, operator: 6 }],
			[4, 23, 483],
			[7, 29, 321]
		]
	},
	proposal_order: {
		jev: [
			[1, 1, 485],
			[7, 2, 353]
		]
	},
	recall_topic: {
		jev: [
			[1, 1, 474, [1, 1, 1, 1], { claude: 1 }],
			[2, 2, 498],
			[3, 2, 602.5],
			[4, 8, 492.5],
			[5, 9, 486],
			[7, 1, 663]
		]
	},
	repeats_group: {
		jev: [
			[1, 8, 473.5, [8, 3, 8, 3], { claude: 8 }],
			[2, 8, 492],
			[5, 8, 490.5],
			[6, 8, 311],
			[7, 204, 320]
		]
	},
	rule_check: {
		jev: [
			[1, 302, 494.5, [36, 32, 40, 34], { mixed: 4, claude: 36 }],
			[2, 785, 494, [14, 6, 14, 6], { claude: 14 }],
			[4, 369, 490],
			[5, 1137, 490],
			[6, 43, 350],
			[7, 16, 352]
		]
	},
	search_grade: {
		jev: [
			[1, 2, 500, [2, 2, 2, 2], { claude: 1, session: 1 }],
			[2, 21, 464, [14, 12, 14, 12], { session: 23 }],
			[3, 4, 475.5, [4, 3, 4, 3], { session: 6 }],
			[4, 103, 479, [49, 38, 49, 38], { session: 81 }],
			[5, 3, 475, [2, 0, 2, 0], { session: 3 }]
		]
	},
	semantic_tag: {
		jev: [
			[1, 29, 495, [19, 17, 19, 17], { claude: 19 }],
			[2, 391, 511, [5, 4, 5, 4], { claude: 5 }],
			[3, 378, 507.5],
			[4, 318, 503.5],
			[5, 720, 494],
			[6, 117, 371],
			[7, 175, 360]
		]
	},
	session_judge: {
		jev: [
			[1, 67, 502, [22, 14, 22, 14], { git: 7, claude: 15 }],
			[2, 552, 504, [58, 54, 58, 54], { git: 55, claude: 3 }],
			[3, 1118, 487, [112, 102, 112, 102], { git: 112 }],
			[4, 2117, 497, [136, 122, 136, 122], { git: 136 }]
		]
	},
	skill_trigger: {
		jev: [
			[1, 4, 766.5, [4, 4, 4, 4], { claude: 4 }],
			[2, 54, 726, [54, 53, 54, 53], { claude: 54 }],
			[3, 378, 829, [378, 300, 378, 300], { claude: 378 }],
			[4, 164, 724.5, [162, 133, 162, 133], { claude: 162 }],
			[5, 204, 781, [204, 156, 204, 156], { claude: 204 }],
			[6, 216, 680, [216, 142, 216, 142], { claude: 216 }],
			[7, 262, 500, [262, 159, 262, 159], { claude: 262 }]
		]
	},
	steerer_checklist: {
		jev: [
			[1, 93, 505, [89, 2, 90, 3], { mixed: 30, claude: 119, session: 10 }],
			[2, 702, 513, [39, 12, 39, 12], { claude: 46, session: 2 }],
			[4, 254, 504, [8, 0, 8, 0], { claude: 8 }],
			[5, 1196, 508, [22, 2, 22, 2], { claude: 22 }],
			[6, 518, 366, [2, 0, 2, 0], { claude: 2 }],
			[7, 422, 363, [3, 0, 3, 0], { claude: 3 }]
		]
	},
	step_class: {
		jev: [
			[1, 21, 491, [16, 14, 20, 17], { mixed: 17, claude: 16 }],
			[2, 207, 488, [4, 4, 4, 4], { claude: 4 }],
			[4, 4, 469.5],
			[5, 56, 508],
			[6, 3, 347],
			[7, 3, 386]
		]
	},
	supply_verdict: {
		jev: [
			[1, 535, 469],
			[2, 2319, 463, [50, 50, 50, 50], { claude: 50 }],
			[3, 2959, 470],
			[4, 6960, 473],
			[5, 11492, 431],
			[6, 4856, 337],
			[7, 5284, 340]
		]
	},
	text_origin: {
		jev: [
			[1, 244, 492, [15, 4, 15, 4], { claude: 15 }],
			[2, 2241, 493, [35, 17, 35, 17], { claude: 35 }],
			[3, 2859, 476],
			[4, 5857, 487],
			[5, 11873, 482],
			[6, 463, 398],
			[7, 645, 358]
		]
	},
	thread_pick: {
		jev: [
			[1, 195, 499, [45, 44, 54, 51], { mixed: 9, claude: 45 }],
			[2, 604, 497, [5, 5, 57, 28], { mixed: 52, claude: 5 }],
			[3, 809, 490, [0, 0, 53, 13], { mixed: 53 }],
			[4, 734, 480, [0, 0, 70, 6], { mixed: 70 }],
			[5, 426, 497, [0, 0, 15, 2], { mixed: 15 }],
			[6, 7, 325],
			[7, 1, 343]
		]
	},
	thread_status: {
		jev: [
			[1, 21, 513, [17, 16, 17, 16], { claude: 15, session: 4 }],
			[2, 120, 498, [13, 11, 13, 11], { claude: 1, session: 22 }],
			[3, 96, 520, [1, 0, 1, 0], { session: 1 }],
			[4, 75, 512, [6, 2, 6, 2], { session: 7 }],
			[5, 62, 521.5],
			[6, 70, 442.5],
			[7, 152, 374.5]
		]
	},
	topic_assign: {
		jev: [
			[1, 1, 490, [1, 1, 1, 1], { claude: 1 }],
			[2, 9, 473, [6, 2, 6, 2], { operator: 6 }],
			[3, 134, 493, [104, 104, 104, 104], { operator: 104 }],
			[4, 90, 479.5, [14, 14, 14, 14], { operator: 14 }],
			[5, 127, 463],
			[6, 112, 342.5],
			[7, 104, 344.5]
		]
	},
	topic_merge: {
		jev: [
			[1, 2648, 471, [50, 50, 50, 50], { claude: 50 }],
			[2, 19, 480],
			[3, 123, 476],
			[4, 119, 485],
			[5, 248, 451],
			[6, 185, 335],
			[7, 121, 329]
		]
	},
	turn_guard_precheck: {
		jev: [
			[1, 2, 502.5, [1, 0, 2, 0], { mixed: 3, claude: 1 }],
			[2, 6, 492, [0, 0, 5, 1], { mixed: 9 }],
			[5, 4, 459.5]
		]
	},
	turn_judge: {
		jev: [
			[1, 232, 494.5, [43, 28, 43, 28], { claude: 43 }],
			[2, 1737, 501, [7, 3, 7, 3], { claude: 7 }],
			[3, 2045, 487],
			[4, 3108, 491],
			[5, 5227, 483],
			[6, 720, 349],
			[7, 687, 353]
		]
	},
	verifier_precheck: {
		code_rule: [
			[2, 1, null, [0, 0, 1, 0], { mixed: 2 }],
			[4, 2, null],
			[5, 1, null]
		],
		jev: [
			[1, 80, 496.5, [42, 41, 53, 42], { mixed: 22, claude: 42 }],
			[2, 25, 485, [8, 7, 13, 9], { mixed: 8, claude: 8 }],
			[4, 7, 473],
			[5, 18, 502]
		]
	},
	weasel_after: {
		jev: [[1, 5, 481, [5, 1, 5, 1], { claude: 5 }]]
	}
};

export function realWeekly(point: string): AnswererWeek[] {
	return Object.entries(WEEKLY[point] ?? {}).flatMap(([answerer, rows]) =>
		rows.map(([week, calls, median, labels = [0, 0, 0, 0], writers = {}]) => ({
			answerer,
			week: WEEKS[week] as string,
			calls,
			latency_p50_ms: median,
			writers,
			checked: labels[0],
			checked_right: labels[1],
			labelled: labels[2],
			labelled_right: labels[3],
			unsure: 0,
			unsure_right: 0
		}))
	);
}

/** Calls, applied, failed, refused, spend, p95 ms, labels short, AUROC, findings: the last 14 days. */
type ScoreRow = [
	calls: number,
	applied: number,
	failed: number,
	refused: number,
	spend: number,
	p95: number,
	labelsShort: number,
	auroc?: number | null,
	findings?: string[]
];

const SCORES: Record<string, ScoreRow> = {
	turn_judge: [1541, 1495, 7, 6, 0.0974, 721, 30],
	correction_classifier: [2020, 1474, 85, 84, 0.0519, 757, 30],
	lesson_supply: [1288, 1271, 17, 2, 0.069, 1005, 30],
	thread_pick: [8, 6, 2, 2, 0.0002, 643, 30, null, ['fails open on 25% of 8 calls (bar 5%)']],
	recall_topic: [1, 0, 0, 0, 0.0, 663, 30],
	topic_assign: [216, 160, 1, 1, 0.0248, 711, 30],
	lesson_relation: [1508, 1263, 10, 10, 0.0523, 399, 30],
	lesson_relate: [521, 296, 1, 1, 0.0275, 634, 30],
	lesson_audience: [297, 0, 0, 1, 0.0237, 951, 30, null, ['no call in mode on applied anything']],
	topic_merge: [342, 342, 0, 0, 0.0108, 748, 30],
	semantic_tag: [305, 185, 2, 2, 0.0178, 784, 30],
	supply_verdict: [13855, 11428, 7, 4, 1.4761, 502, 30],
	repeats_group: [212, 212, 0, 0, 0.009, 517, 30],
	skill_trigger: [
		478,
		478,
		0,
		0,
		0.5016,
		1226,
		0,
		0.7428,
		[
			'of 478 labelled applied decisions, the share that were right has a lower bound of 0.59, under the bar 0.60',
			'right on 301 of 478 labelled outcomes (63%), under the bar 75%'
		]
	],
	proposal_order: [2, 2, 0, 0, 0.0001, 364, 30],
	label_prelabel: [3, 3, 0, 0, 0.0001, 914, 30],
	text_origin: [1145, 9, 6, 3, 0.0376, 958, 30],
	probe_session: [78, 77, 1, 1, 0.0017, 852, 30],
	directive: [197, 187, 0, 0, 0.0106, 1073, 30],
	prod_detect: [
		1086,
		966,
		120,
		119,
		0.0241,
		680,
		30,
		null,
		['fails open on 11% of 1086 calls (bar 5%)']
	],
	diagnostic_phrase: [545, 396, 2, 2, 0.0109, 982, 30],
	code_finding_keep: [7, 6, 0, 0, 0.0004, 581, 30],
	change_author: [
		28504,
		1619,
		3139,
		3134,
		2.7199,
		483,
		30,
		null,
		['fails open on 11% of 28504 calls (bar 5%)']
	],
	blocked_dialog: [50, 25, 0, 0, 0.0011, 851, 30],
	leaf_judge: [8, 6, 0, 0, 0.0012, 627, 30],
	mail_reply_link: [200, 158, 2, 0, 0.0171, 942, 30],
	project_merge: [29, 5, 0, 0, 0.0006, 355, 30],
	thread_status: [252, 24, 1, 1, 0.0112, 986, 30],
	fleet_stop_check: [14, 14, 0, 0, 0.0005, 534, 29],
	fleet_commit_message: [14, 14, 0, 0, 0.0016, 807, 30],
	fleet_effort: [78, 75, 0, 0, 0.004, 1118, 30],
	commit_message: [10, 0, 0, 0, 0.0008, 339, 30],
	criteria_contract: [558, 555, 3, 3, 0.0329, 710, 30],
	criteria_source: [86, 84, 2, 1, 0.0055, 958, 30],
	ended_on: [2070, 2061, 9, 8, 0.0652, 673, 30],
	note_gate: [4, 4, 0, 0, 0.0003, 399, 30],
	rule_check: [59, 49, 0, 0, 0.0091, 426, 30],
	steerer_checklist: [940, 932, 6, 6, 0.1859, 760, 25],
	step_class: [6, 6, 0, 0, 0.0002, 389, 30]
};

export function realScore(point: string): PointScore | null {
	const row = SCORES[point];
	if (row === undefined) return null;
	const [calls, applied, failed, refused, spend, p95, labelsShort, auroc = null, findings = []] =
		row;
	return {
		counts: {
			point,
			calls,
			applied_on: applied,
			fail_open: failed,
			schema_errors: 0,
			refused,
			question_refusals: 0,
			cost_usd: spend,
			latency_p50_ms: null,
			latency_p95_ms: p95,
			labelled: 0,
			labelled_last_7d: 0
		},
		auroc,
		labels_per_day: 0,
		labels_short: labelsShort,
		applied_labelled: 0,
		applied_right: 0,
		applied_precision_lower: null,
		findings
	};
}

/** Every point the server lists, in its order: id, label (null when no code asks it any more), area. */
export const POINTS: [point: string, label: string | null, area: string][] = [
	['turn_judge', 'Turn judge', 'judges'],
	['correction_classifier', 'Correction classifier', 'judges'],
	['session_judge', 'Session judge', 'judges'],
	['lesson_supply', 'Lesson supply floor', 'memory and lessons'],
	['thread_pick', 'Thread pick', 'memory and lessons'],
	['recall_topic', 'Recall topic', 'memory and lessons'],
	['lesson_shape', 'Lesson shape', 'memory and lessons'],
	['topic_assign', 'Topic assigner', 'memory and lessons'],
	['lesson_relation', 'Lesson relations', 'memory and lessons'],
	['lesson_relate', 'Write-time relate', 'memory and lessons'],
	['lesson_audience', 'Lesson audience', 'memory and lessons'],
	['topic_merge', 'Topic merge', 'memory and lessons'],
	['semantic_tag', 'Semantic tagger', 'memory and lessons'],
	['supply_verdict', 'Supply verdict', 'judges'],
	['search_grade', 'Search grade', 'memory and lessons'],
	['repeats_group', 'Repeats grouping', 'memory and lessons'],
	['skill_trigger', 'Skill trigger eval', 'memory and lessons'],
	['proposal_order', 'Proposal queue order', 'memory and lessons'],
	['label_prelabel', 'Label pre-labelling', 'judges'],
	['probe_session', 'Probe session', 'capture'],
	['directive', 'Directive authorise or forbid', 'capture'],
	['prod_detect', 'Prod detection', 'steering'],
	['diagnostic_phrase', 'Diagnostic phrases', 'steering'],
	['weasel_after', 'Weasel words after the stream', 'steering'],
	['gate_blame', 'Gate blame', 'launch, mail and tools'],
	['code_finding_keep', 'Code finding reasons', 'launch, mail and tools'],
	['change_author', 'Change author', 'launch, mail and tools'],
	['blocked_dialog', 'Blocked dialog', 'launch, mail and tools'],
	['needs_operator', 'Needs operator', 'launch, mail and tools'],
	['problem_solver', 'Problem solver pick', 'launch, mail and tools'],
	['leaf_judge', 'Fleet leaf judge', 'launch, mail and tools'],
	['mail_reply_link', 'Mail reply linkage', 'launch, mail and tools'],
	['project_merge', 'Project merge suggestion', 'launch, mail and tools'],
	['thread_status', 'Thread status suggestion', 'launch, mail and tools'],
	['docs_agent', 'Docs agent', 'launch, mail and tools'],
	['log_group', 'Log grouping', 'launch, mail and tools'],
	['fleet_stop_check', 'Fleet stop check', 'fleet'],
	['fleet_wake_check', 'Fleet wake check', 'fleet'],
	['fleet_triage', 'Fleet check triage', 'fleet'],
	['fleet_commit_message', 'Fleet commit message', 'fleet'],
	['fleet_effort', 'Fleet effort split', 'fleet'],
	['commit_message', null, 'launch, mail and tools'],
	['criteria_contract', null, 'launch, mail and tools'],
	['criteria_source', null, 'launch, mail and tools'],
	['ended_on', null, 'launch, mail and tools'],
	['note_gate', null, 'launch, mail and tools'],
	['rule_check', null, 'launch, mail and tools'],
	['steerer_checklist', null, 'launch, mail and tools'],
	['step_class', null, 'launch, mail and tools'],
	['text_origin', null, 'launch, mail and tools'],
	['turn_guard_precheck', null, 'launch, mail and tools'],
	['verifier_precheck', null, 'launch, mail and tools']
];
