---
name: page-tour
description: Add or rework a guided spotlight tour ("Take a tour") on a page of the mike SPA, using the shared PageTour component. Each step dims the page, cuts a spotlight around a real element, and anchors a popover with an arrow to it. Use when asked to add a tour, walkthrough, onboarding, or coach marks to a page, or when an existing tour is a modal slideshow that does not point at the UI.
argument-hint: <route, e.g. /sessions or frontend/src/routes/sessions/+page.svelte>
---

# /page-tour — spotlight tours for SPA pages

A tour is a short sequence of **coach marks pinned to real UI**. Each step points at one
visible element and tells the user what they can *do* with it. The home page (`/`) is the
reference implementation.

A deck of modals that are not tied to anything on the page is the anti-pattern this skill
exists to prevent. NN/g found that such upfront slideshows do not improve task success, and
users rated the tasks harder after one
(<https://www.nngroup.com/articles/mobile-tutorials/>).

## What already exists (do not rebuild it)

| Piece | Where | What it does |
|---|---|---|
| `PageTour` | `frontend/src/lib/components/shared/PageTour.svelte` | Overlay, spotlight, popover, keyboard, focus. Takes `steps`, `bind:open`, `label`, `onClose(completed)` |
| `TourStep` | exported from `PageTour.svelte` (module script) | `{ target?: string; title; body; placement?: 'top'\|'bottom'\|'left'\|'right'\|'auto' }` |
| Geometry | `frontend/src/lib/tour/tourGeometry.ts` (+ `.test.ts`) | Pure placement maths: spotlight padding, flip order, viewport clamping, arrow position, fallback when no side fits |
| Reference use | `frontend/src/routes/+page.svelte` (`HOME_TOUR_STEPS`) and `routes/page.stories.svelte` | Six anchored steps plus a story that asserts the spotlight covers its target |

Behaviour you get for free:

- An SVG-mask overlay dims everything except a padded cutout (8px) around the target. A
  `--focus` ring marks the cutout and animates between steps.
- The target is scrolled into view (`block: center`, or `start` if it is taller than 70% of
  the viewport; smooth scroll unless the user prefers reduced motion). A rAF loop keeps the
  spotlight and popover pinned through scrolling, resizing, and reveal animations.
- The popover prefers `placement`, then tries the opposite side, then the remaining sides. If no
  side has room (a target bigger than the screen), it sits at the bottom of the viewport with no
  arrow (`data-side="overlay"`).
- Steps whose `target` matches nothing when the tour opens are **dropped**, and the progress
  count reflects that. A step with no `target` is centred with no spotlight; use that
  sparingly.
- The overlay blocks clicks on the page, so a click cannot navigate away mid-tour, and a
  click on the overlay does not close the tour.
- Keyboard: `→` next, `←` back, `Esc` closes, and `Tab` cycles inside the popover.
- A11y: `role="dialog"` `aria-modal="true"`, labelled by the step title and described by the
  body; the popover takes focus on every step, progress is announced through
  `aria-live="polite"`, and focus returns to the trigger when the tour closes.
- Controls: progress text ("Step 2 of 6") plus dots, Skip tour (on every step except the
  last), Back, and Next, which becomes Done on the last step.

## Procedure

1. **Read the page** and list what is genuinely unfamiliar or non-obvious on it. Skip
   obvious chrome (search box, settings icon, close buttons); NN/g warns against spending tour
   steps on it (<https://www.nngroup.com/articles/mobile-app-onboarding/>).
2. **Pick 4–6 steps** (3 is fine for a small page). The usual advice is 3–5, and tours of 4–6
   short steps are the upper bound
   (<https://www.appcues.com/blog/product-tours-walkthroughs-ultimate-guide>). Order them the
   way the eye reads the page, top to bottom. Every step needs a target.
3. **Give each target a stable hook.** Target `[data-slot="…"]`, or `data-slot` plus a data
   attribute (`[data-slot="destination-group"][data-accent="levers"]`). Never target a
   Tailwind or scoped class, a text match, or an `nth-child`. If an element has no hook, add a
   `data-slot` (or a data attribute that is useful anyway) to the component root. Do not add
   tour-only attributes to shared primitives (`ui/button` overwrites `data-slot`).
4. **Write the copy.** The title names the thing in 2–5 words. The body is one or two
   sentences that say **what the user can do there** ("Open a row to read its turns as they
   arrive"), not a list of features. Follow the house copy rules: plain words, no em dashes,
   no internal jargon. The last step points at the end of the page, gives a next action, and
   says the tour can be replayed from **Take a tour**.
5. **Wire it** into the page header next to the title:
   ```svelte
   let tourOpen = $state(false);
   const STEPS: TourStep[] = [{ target: '[data-slot="x"]', title: '…', body: '…' }, …];
   <Button variant="outline" onclick={() => (tourOpen = true)}>
     <Compass class="size-4" aria-hidden="true" /> Take a tour
   </Button>
   <PageTour bind:open={tourOpen} steps={STEPS} label="<Page> tour" />
   ```
   Do **not** auto-launch the tour on page load. It is opt-in and can be replayed; unprompted
   tours are the pattern NN/g measured as unhelpful. If a first-visit nudge is ever wanted,
   make the trigger more prominent rather than opening the overlay.

## Changing PageTour itself

- Keep placement logic in `tourGeometry.ts` as pure functions; the component only measures and renders.
- The tracking loop must not read reactive state synchronously inside the `$effect`: it
  compares against a local `last` rect. Reading `targetRect` there makes the effect depend on
  the value it writes.
- Use tokens only (`--focus`, `--card`, `--background`, `--dur-2`, `--ease-snap`, …) and
  keep the popover visibly different from real controls (focus-blue border, "<Page> tour"
  kicker), so nobody mistakes a hint for UI (NN/g coach-mark guidance,
  <https://www.nngroup.com/articles/mobile-instructional-overlay/>).
- Keep `prefers-reduced-motion`: no transitions and instant scroll.
- The arrow is a sibling of the popover, not a child, because augmented-ui's clip-path would
  cut it off.

## Anti-patterns

- Modal slides with no target (the old home tour).
- More than about 6 steps, or one step per card in a grid. Spotlight the group instead.
- Copy that describes instead of instructing ("This is the Levers group").
- Spotlighting something that is not rendered in the page's common state. It is dropped
  silently.
- Letting the highlighted element take clicks during the tour. The user leaves mid-tour and
  loses their place.
