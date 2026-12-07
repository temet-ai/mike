# Dispatch discipline

## Every worker prompt contains

1. **The spec/plan excerpt it needs, pasted in.**
2. **A file allowlist** — explicit paths/dirs it may touch.
3. **Read-only vs write**, stated explicitly. Recon agents are read-only.
4. **Stop conditions** — "if you need a file outside the allowlist, or hit X, stop and report
   instead of improvising."
5. **Return contract** — a summary; never file dumps. If the unit modified any test, assertion,
   fixture or snapshot baseline, the worker lists each with a one-line reason.
6. **Expected duration.**

## Review and fix rounds

- Review a worker's result against its unit's spec and allowlist. Small cosmetic or quality-of-life
  fixes inside the code it touched may be asked for once, in the first review.
- A fix round sends back only what fails the spec or what the diff broke, numbered. The worker
  fixes those, runs the check for each and the tests of the code it touched, and reports both.
- A later review checks only those items and the fix diff. Anything larger or outside the unit is
  filed as an issue or spawned off as a session, never added to the unit.

### Phasing

- Sequence *across* phases only where a later phase depends on an earlier one's output. *Within*
  a phase, fan out every unit whose file scope is disjoint (the Workflow tool, per `routing.md`).
