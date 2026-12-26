import type { Fit } from '$lib/api/decisions';
import { isLessonFit, measuredSteps, resultOf, testedOf } from './progress';

/** The help beside the headings, which says only what is true of the fits this point has. */
export function helpOf(fits: readonly Fit[]) {
	const lessons = fits.length > 0 && fits.every(isLessonFit);
	const steps = fits.flatMap((fit) => measuredSteps(fit.curve ?? []));
	const previews = fits
		.filter((fit) => resultOf(fit) === 'preview' && measuredSteps(fit.curve ?? []).length > 0)
		.map((fit) => testedOf(fit).kind);
	const onHard = previews.length > 0 && previews.every((kind) => kind === 'part');
	const colour = 'The line is cyan only for a model that is clearly above the grey area.';
	return {
		part: `A fit learns a small model from proven past cases and tests it on newer ones.${
			fits.length > 0 ? ' Every number is in the table under Fits.' : ''
		}`,
		time: lessons
			? 'Every fit of the question and what came of it. A model for lessons is not compared with what mike does without it, so it has no Before and After.'
			: 'Both bars of a fit answered the same newer cases, without and with the fitted model. The next fit is tested on newer cases again, so its bars can also move because the cases changed.',
		curve: lessons
			? `The same fit, learned from a quarter, half and all of its session families and tested each time on the same lessons that can be checked. This is the model alone. ${colour}`
			: `The same fit, learned from a quarter, half and all of its training sessions and tested each time on the same cases. This is the model alone. Over time counts what mike would have answered with it, so the figures differ. ${colour}`,
		preview: `There are too few cases for a model that may answer. mike learned from the cases it has, to see whether there is anything to learn. ${
			lessons
				? 'The result is tested on lessons that can be checked'
				: onHard
					? 'The result is tested on hard or partial cases'
					: 'What it was tested on stands beside it. The result makes no model'
		} and answers nothing.`,
		has: 'Counted at the newest fit of the question.',
		sessions: lessons
			? 'Separate session families. A session and those started from it count as one.'
			: 'Separate sessions or tasks. Ten cases from one session count as one.',
		same: `The most test cases that one answer gets right when it is always given. The grey area shows this score only when it is known. A lead is too close to tell under 10 test cases, or when luck alone gives it 5 times in 100 or more.${
			steps.some((step) => step.right_if_same !== null && typeof step.best_fixed !== 'number')
				? ' Where a fit did not record the most, this is what the more common answer of its training cases gets.'
				: ''
		}`,
		loss: "How far the model's chances were from the right answers. Being sure and wrong costs the most. Lower is better, and 0 is perfect.",
		tested: lessons
			? 'Only lessons that can be checked, so this says nothing about the others.'
			: 'Cases that stand for the point settle the whole question. Hard ones are cases mike was unsure about, and partial ones prove only a part. Before and After count only the first kind.'
	};
}
