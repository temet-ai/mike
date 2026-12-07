# Feature removal sweep

Read this when you are removing or changing a feature, or checking that a removal was complete and deployed.

When removing or changing a feature, do not stop at code and in-repo docs. Sweep every layer the feature touched:
- Code and tests.
- Database objects the feature created: tables, indexes, and the migrations that made them. Add a migration to drop or change what is no longer needed.
- Repo docs and the public site documentation. They are separate places, so check both.

Why: earlier work that covered only code left stale tables, indexes and public docs behind, and the operator had to correct it.

Then carry the work through to deployment, unless the operator says otherwise. A request like "let's get them done and deployed" means the job ends at deployed, not at a finished change. When you review such work, report which layers were checked and whether it was deployed.

Lessons: 3242.
