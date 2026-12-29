# Memory: make a correction stick

Memory keeps what you corrected in one session and puts it in front of the next one. A
correction becomes a **lesson**: a short standing rule for a project, such as "Put Homebrew
first on the install page." Later sessions in that project can be handed it, ask for it by
topic, or find it by search. mike also keeps a search over your project's notes, Claude Code
memory files and skills. Recording a lesson does not itself edit your project files, but
current builds can route standing lessons into `.claude/rules/mike-lessons.md` automatically.
Writing learned skills is a separate choice: the default asks you first, while **Ship when
it passes review** allows accepted skills to be written automatically for that project.

Some of this is on in a fresh install and some is off. The table under
[What is on in a fresh install](#what-is-on-in-a-fresh-install) says which, and what each
part sends to Anthropic or off your machine; [Privacy](privacy.md) has the full list.

Open <http://localhost:9990/memory> for the **Memory** page. **Skills** and **Proposals**
sit beside it in the menu, as the pages for lessons that become files in a project.

![The top of the Memory page, with its run status](images/memory.png)

This is a fictional example: a project `~/projects/site`, a session named `docs`
and one correction. Nothing on the picture is a real prompt.

## Keep a correction as a lesson

Continue the example. Halfway through the session `docs` (goal "Rewrite the install page")
you tell Claude: "Put Homebrew first on the install page." You want the next session in
`~/projects/site` to start from that.

First connect [mike's MCP companion](mcp.md) and use a running mike with a database. You do
not need automatic lesson proposals, a judge model or embeddings to record this correction.

1. Ask Claude: "Record a correction lesson for this project: put Homebrew first when writing
   install pages. Use the topic install-page and scope it to the project, not an agent."
   Claude calls `record_lesson` with the actual project path, kind `correction` and the rule.
   A short rule with a clear situation is more useful than a recap of the whole session.
2. Or let Claude write the rule at the end of an answer as
   `<mem:update topic="install-page" kind="correction">Put Homebrew first on the install page.</mem:update>`.
   mike reads these tags out of finished turns and stores each as a lesson. A tag only
   counts in the turn's last reply, not in text written before a tool call. `kind` is
   `correction`, `convention`, `warning` or `preference`; a tag without one is stored as
   `convention`. This runs by default and makes no model call.
   You can add who the rule is for: `audience="operator"` for sessions you type into yourself, or
   `audience="any"` for every session, those a program starts included. With `record_lesson`, end the
   text with a line `audience: any` instead; it is taken out of the rule. Without it mike decides.
3. Check it was stored. Ask Claude to call `list_lessons` for the same project path and
   show the new lesson's id, text, kind and topic. Keep the id so you can distinguish it from
   an older similar rule. A promise to remember is not proof that the tool saved anything;
   check the tool result. A source session is recorded when one was supplied.

Keep the topic ordinary (`install-page`) for this example. A topic starting with `shared:`
explicitly shares an accepted rule across projects; use that only when you want that wider
scope. While the `recall_injector` switch is on, a shared lesson is not sent as text on a machine
where one of your own rules in `~/.claude/rules` already says the same, because every session there
loads that file. Everywhere else the lesson is still sent.
Setting `agent_name` instead restricts automatic delivery to that persona, rather than the
primary session.

A third way needs a model provider and is off by default: with the `judge_lessons` switch
on, mike drafts a lesson from a correction it noticed. The settings page shows this switch
under its raw name, `judge_lessons`, with no label or description, and it only runs while
the **Steerer** switch is also on. That sends the correction and the
turns around it to the provider you set up with `mike setup models`; see
[the judge](judge.md) for providers and what is sent.

A stored lesson does nothing to a session until it reaches its context. Direct lesson
injection starts off; on current builds, promotion can instead write a standing rules file
that Claude loads. Check the route below rather than treating the injection switch as a
guarantee that no learned rule enters a session.

## Get a lesson into the next session

There are three request-time automatic delivery paths. Each can add lesson text to what Anthropic
receives, so each is a switch you choose. You can also ask an MCP tool to read a lesson
without enabling automatic delivery. Standing rules loaded from a file are a separate
path; see [lesson routes](#check-which-route-a-lesson-takes).

| How | What happens | Switch |
|---|---|---|
| Session lessons | Selects relevant project and shared lessons for the current conversation, up to 5 per injection (the **Max lessons to inject** setting); recently delivered content is suppressed; current builds can resend it after 40 observed requests | **Inject lessons** |
| Recall | When Claude writes `<mem:recall topic="install-page"/>` in an answer, mike adds the lessons for that topic to the next request, up to 3 per topic | **Recall from project memory** |
| Subagent lessons | On a subagent's turns, lessons scoped to that agent | **Agent lessons** |

To check the example end to end:

1. Open <http://localhost:9990/settings> and turn on **Inject lessons**. This enables delivery,
   not the model-backed lesson proposer. A session already running keeps the delivery
   settings it started with, so open a new session in the same project folder.
2. Ask something relevant, such as "Review the order of installation methods in install.md."
   mike selects lessons against the conversation; a stored lesson is not guaranteed to
   appear on the first request or on an unrelated question. If Claude stored the lesson as
   "When writing install pages, ...", it also needs **Decisions**; see
   [Lessons that open with a situation](#lessons-that-open-with-a-situation).
3. Open that session's request ([Read a session](reading-sessions.md)). For proxy-delivered
   lessons, look for the correction in **Sent** and the lesson entry in **Transformations**;
   **Original** remains what Claude Code sent. The **Lessons touching this session** panel
   shows which lessons the session was shown and when.
4. Check the result separately: did Claude actually put Homebrew first? Delivery shows that
   it received the rule, not that it followed it.

If recall is also enabled, some lessons are offered as topics to recall rather than as full
text. In a session with tether, tether adds the lessons and mike stands aside, so that
no lesson is added twice. A missing proxy transformation alone therefore does not prove
that no lesson was supplied. Check the captured context and the lesson-delivery panel before
changing settings; see [Mods](mods.md).

`mike features recommended` turns these three on, plus diagnostic reminders (below).
Newer post-alpha.5 builds also enable code recording, scans and proactive findings delivery;
read [the preset choices](settings.md#the-three-starting-points) before applying it.
`mike features watch-only` turns them off and `mike features everything` turns on every
switch in mike, including ones that send text to a model. With mike not running, the
command says so and saves the choice for the next start. Each preset is also a choice in
[setup](setup.md), and every switch is at <http://localhost:9990/settings>. See
[Settings](settings.md).

With **Decisions** on, mike asks its decision model whether a lesson fits the prompt, and holds back
the ones that do not. When the mike mod delivers the lessons, or the session is a Codex one, 5 in 100 of
the held lessons are sent anyway, picked at random, so that mike can learn whether holding them was
right. A lesson whose situation has not come up is never sent this way. Change the share with
`decision_labels.let_through_percent`; 0 turns it off.

A session forked from another one (`--fork-session`, or `mike spawn fork`) is not given lessons that are
already in the conversation it copied.

Codex sessions can get lessons too; see [Codex sessions](codex.md#lessons-and-checks).

Proxy-delivered lessons and recall ride the request as context; they do not wake an idle
Remote Control session. Other features, such as a steerer or session mail, have different
delivery rules. For a proxy-added lesson, the stored original remains unchanged and the
forwarded request carries the additional block.

## Check which route a lesson takes

Current source builds after alpha.5 choose a route during `mike learning promote` on a
machine with an eligible project checkout. These routes and revision tags are not part of
alpha.5. Check your installed version and promotion report rather than assuming the latest
source is deployed on your machine.

| Route | Where the lesson belongs | What to check |
|---|---|---|
| `standing` | Generated `.claude/rules/mike-lessons.md` in the selected checkout | The file exists, contains the current wording, and Claude actually loaded it |
| `injection` | Request-time lesson selection | Delivery is enabled, the lesson is eligible and relevant, and the current revision is not already in the request |
| `covered` | Existing hand-written `CLAUDE.md`, `AGENTS.md` or rules text | The reported `covered_by` file really expresses the same rule and applies to this session |

A lesson without a route row defaults to injection. Standing and covered lessons are left
out of the primary-session proxy and mod injection selection; this is a routing decision,
not a verdict that the lesson was used. Standing selection is capped at 60 lessons, favors
newer eligible lessons, and excludes operator-only lessons, agent-specific lessons,
shared/verifier topics and lessons that a [project review](#lessons-that-mike-rewords)
reworded or took out of the file. A change to operator-only affects future selection; check that the
existing rules file was reconciled before assuming the lesson was removed. Not every accepted
lesson becomes a standing rule, and a standing rule is not a generated skill.

Coverage is an embedding-based comparison, not proof that two instructions mean the same
thing. It needs an available embedding model and lesson vectors; the report explains when
coverage was skipped or failed. The hand-written instruction text is embedded at the
configured destination, subject to the remote-embedding permission. Review
[Privacy](privacy.md) before enabling that comparison. Without coverage results, the
promoter can still choose standing or injection routes.

Generated rule lines and lesson references carry tags such as `[lesson:123 rev:2]`.
The revision increases when stored lesson text changes. The primary-session proxy and mod
inspect the request for these tags: a matching revision suppresses another copy; an older
revision does not. Legacy `[lesson:123]` tags have no revision and still count as held for
that id. Do not add tags merely to mark a lesson as read: matching text anywhere in the
request can suppress delivery, even when it is only quoted. Held means present according
to this marker, not understood or followed. The request manifest can record
`session_lessons_already_present` instead of a new injection; inspect **Original** as well
as **Sent** before treating the absence of an added block as a failure.

On continued threads, the current request may contain only new messages, not the earlier
lesson tags. Post-alpha.5 source containing [PR #387](https://github.com/temet-ai/mike/pull/387)
lets the proxy's held-tag reader inspect the recovered earlier-turn chain as well as the
current body, including captured streamed replies. A tag missing from **Original** alone
therefore does not prove the lesson was absent from the conversation. This is recognition
of earlier context, not a rewrite of an old request or proof that the lesson was followed.

In the earlier PR #387 behavior, an unrecovered predecessor chain meant unavailable
earlier turns; an unseen earlier tag could not suppress another copy by itself.
Post-alpha.5 source containing [PR #440](https://github.com/temet-ai/mike/pull/440)
also retains partial history. When history is not whole, enabled stages that require
whole history, including session lessons, agent lessons, recall and memory keeper,
record `history_unknown` and skip that request. This is not evidence that a lesson is
already present or was injected. The request can continue while a database restore
runs in the background; that does not guarantee recovery on the same request.
Do not diagnose every repeated lesson as a new
learning event, or treat a merged reader fix as proof that your live chain is complete.
This also does not repair older per-turn change records.

A route is not a file-write receipt. Routes are saved before generated files are written,
and a file without mike's marker line is left alone and reported. A missing or
stale standing file can therefore coexist with a standing route and suppressed injection.
Read the promotion report, and settle each file it lists under `conflicts` as described in
[files mike wrote that changed](#files-mike-wrote-that-changed) before relying on the rule. Preview with `mike learning promote --dry-run` before applying
promotion again. Dry-run prevents persistent promotion writes, but still computes routes
and can send hand-written instruction text to the configured embedding service for
coverage; it is not an offline preview. Do not delete a rule, clear its route or alter tags
just to silence the warning. Verify the resulting file and a new session's captured context separately.

## Separate storage, delivery and use

These are different checkpoints; do not count one as proof of the next:

| Checkpoint | What it proves | What it does not prove |
|---|---|---|
| Stored | The lesson exists in the project's records | A session received it |
| Supplied | Mike logged delivery evidence; for a standing rule, it can be evidence from elsewhere in the session | The exact request and revision contained the standing rule, or the lesson was followed |
| Judged | A model assessed that supplied item against the turn's evidence | The assessment is infallible |
| Used | The judge found the actions or reply followed or relied on it, without a correction on that point | Every later turn will follow it |

On builds after `v0.1.0-alpha.5`, `list_supplied_items` lists supplied lessons and
work-thread cards for a request or session, with verdicts when available. For a standing
lesson, inspect the captured context and look for the lesson ID and revision before
crediting a particular turn. Use the rationale and turn evidence to interpret a verdict:

- **`not_applicable`**: mike judged that the situation the lesson governs did not arise.
- **`ignored`**: mike judged that the situation applied but found no sign that the lesson
  was followed and no next-message correction on that point. Older assessments can use the
  label differently.
- **No verdict**: no assessment was saved. The item may be pending, ineligible, or too
  ambiguous to score. Do not count it as ignored.

The regular pass can replace older verdicts of the decision model after its questions change. It leaves hand
verdicts and model-written assessments alone. Alpha.5 has no supplied-item ledger or
verdict pass; use the captured request and actual result instead.

On current source builds, the supply-verdict worker checks every ten minutes. A scheduled
pass needs `judge_lessons` enabled, a database, the worker lease and a configured model
client. For machines sharing a database, check the lease holder. There is no overnight or
idle requirement for this pass. The [lesson proposer's quiet budget](https://github.com/temet-ai/mike/blob/main/docs/LEARNING_OPERATIONS.md#quiet-overnight-processing-and-skill-publication)
is separate.

Ten minutes is a check interval, not a verdict deadline. If a verdict is missing, check
the worker's latest outcome and whether the item has a settled, eligible turn. The pass
works in batches, and provider failures or a backlog can delay an assessment. A manual
pass can call the configured model and write verdicts; it is not a read-only status check.
The verdict pass sends supplied text and turn evidence to its configured model provider.

### When the supplied lesson is a poor match

Alpha.5 allowed even a weak positive relevance match for a nonempty query. Current
post-alpha.5 builds instead require a score of at least 0.05 and at least half the best
candidate's score. These are ranking scores, not probabilities that a lesson will help.
The limit of five remains a ceiling, not a target or a quality guarantee; check the actual
supplied text. Current builds can also supply a lesson again after 40 observed requests,
rather than suppressing it for the entire session.

Check which project the session resolves to, especially when several checkouts share a
broad parent project. Alpha.5 had no machine-specific delivery filter. Current builds
exclude lessons assigned to another `machine_uuid`; unassigned lessons remain eligible
across machines within their project or shared scope. A machine name written only in the
lesson's text does not set that restriction.

### Lessons that mike holds back

With **Decisions** on and the **Lesson supply floor** point on **On**, mike asks its
[decision model](decisions.md) about every lesson it picked for your prompt: does following it keep the
work in line with what you asked? A lesson that gets a no is held back until Claude Code compacts the
conversation or you start a new session. When the model gives no answer, plain lessons are sent as if
it were off.

**Topics are asked about too.** A line such as "Project memory topic relevant here: install-page" is
sent only when the lesson behind it gets a yes, so not when the model gives no answer. Your prompt never waits for
a topic: mike asks after your prompt has gone on, and the line comes with a later prompt that is about
the same thing.

**Two lessons with the same rule.** With **lesson_relations.enabled** on, mike compares stored lessons.
When it is at least 90% sure that one repeats or refines the other, only the newer one is sent. The
older one also stays out while the session still has the newer one, or reads it in the project's rules
file. Both stay in your list.

**Some held lessons are sent anyway.** Otherwise mike could never learn that holding one was wrong. About
5 in 100 go out, picked at random, and the judge then says whether the session used them. The same goes for
lessons held back after a tool step, at most once for each lesson until the conversation is compacted or
cleared. In your own sessions this leaves out every lesson whose situation has not come up. In sessions that a program runs,
such as a fleet's, any held lesson can be picked. The two shares are **Held lessons sent anyway (%)** and
**Held lessons sent anyway, program sessions (%)** in [Settings](settings.md); 0 sends none.

### Lessons that open with a situation

Some lessons open with the situation they apply to: "When ...", "Before ...", "On a release
build, ...". With **Inject lessons** on, mike gives such a lesson for a prompt only when its
[decision model](decisions.md) says that the work in the prompt comes to that
situation. Otherwise the lesson is left out, and mike asks again at your next prompt. The same goes
for every text that mike reworded, as described below. Lessons that are plain rules do not wait for
this answer.

To have these lessons given, switch on **Decisions**, as in
[Switch decisions on](decisions.md#switch-decisions-on), and leave the **Lesson supply floor** point
on **On**. `mike features recommended` does not switch decisions on. With decisions off or no
model running, or with that point on **Off** or **Record only**, these lessons are not given for any
prompt. The question sends the decision model the lesson, your prompt, what you asked before it and what
Claude last did; see [Privacy](privacy.md).

Recall, subagent lessons and the project's rules file do not ask this question.

### Lessons that mike rewords

With the lesson calls on (`judge_lessons`, off in a fresh install), mike reviews the lessons of each
project once at least 20 new verdicts say what became of them, and at most about once a day. A verdict
comes only from what a session then did: it ran the command the lesson names, ran one the lesson
forbids, or never came to the moment the lesson is about. Most lessons that are given leave none, so
reviews can be weeks apart. A lesson with verdicts from ten or more sessions that was used in a tenth
of them or fewer may be rewritten so that it opens with the situation it applies to. The new text is given only for a prompt
that comes to that situation, so it needs **Decisions** on. It keeps the record of the text it
replaced when mike works out how likely it is to be useful, and the next review compares the two. At
most two lessons of a project are reworded in one review, and never one that you wrote yourself.

Every session reads the project's rules file, `.claude/rules/mike-lessons.md`, so new wording cannot
limit who gets a lesson that is in it. The review takes such a lesson out of the file instead and
leaves its text as it was, again never one that you wrote yourself. The file changes the next time
the `learning_promote` job writes it. From then on the lesson is given only for prompts it fits,
which needs **Inject lessons** on. A reworded lesson never goes into the file.

The review can also join two lessons that state the same rule into one new text that replaces both, at
most two pairs in one review. It never joins a lesson that you wrote yourself, one that is in the rules
file, or two that are given to different sessions.

A reworded or joined lesson has a new id. The old one is archived as superseded, and its relation names
`project_review`. To see what the last review of a project decided, ask Claude, or read it from
mike:

```sh
curl -s http://localhost:9989/api/projects/<project id or path>/state | jq .review
```

It lists the decisions, the findings mike could not act on, the questions still open, and how many
verdicts wait for the next review.

### Replace a rule deliberately

Writing "the old rule is out of date" in a new lesson does not itself replace it. First
read the old lesson and confirm its id and scope. When you intend to replace it, ask Claude
to call `record_lesson` with the new rule and the old id in `supersedes`, then inspect the
returned lesson and any notes. This declares a confirmed relation from the new rule to the
old one. Both alpha.5 and current code exclude that relation's target from automatic
injection.

Current post-alpha.5 builds also retire the replaced rule and keep its replacement id and
reason. If the id you named already has one live replacement, the create path redirects to
that replacement and returns a note. If it has several live replacements, the note asks
you to identify which one you meant; do not assume the whole chain was replaced.
Model-adjudicated contradictions can also retire the older rule when the adjudicator
agrees. Merely proposing a relation, or writing a correction in prose, is not the same
operation. Check the recorded relation and retirement state, not just the new text.

Retirement is not archival. **Restore** in the archive view does not clear retirement or
remove a supersession relation. If a replacement was wrong, inspect the chain and record
a corrected replacement of the current rule rather than deleting history or assuming
archive Restore will undo it. Recheck delivery in a new request; previously captured
requests still contain what they originally received.

## Find a lesson or a note

Memory is also searchable. In a session, Claude can ask:

- `search_project_knowledge` finds lessons, session notes, earlier turns, mail between
  sessions, work threads, Markdown documents, Claude Code memory files and project skills
  in one query. It matches on text, and on meaning when embeddings are available.
- `read_project_knowledge` returns the full text behind a result.
- `list_project_locations` finds the project a query belongs to.
- `recall_project_context` returns the latest corrected turns and the active lessons in one
  call.

In the example, searching for "Homebrew" finds the lesson and the turn where you made the
correction.

Alpha.5 indexes the registered checkout's Claude memory files (except `MEMORY.md`) and
`.claude/skills/<skill>/SKILL.md`. Current post-alpha.5 source builds also index checkout
instructions from `CLAUDE.md`, `AGENTS.md`, `.claude/rules` and `.claude/agents`.

### Machine-wide Claude sources

In current source builds, a database-backed mike scans its Claude home automatically,
about every two minutes. It uses `CLAUDE_CONFIG_DIR` when set, otherwise `$HOME/.claude`.
The machine-wide sources are `agents`, `skills`, `rules` and `agent-memory`; the rules
source also includes the home-level `CLAUDE.md` when the rules directory exists. This is
not a recursive import of every file in your home directory. Generated instruction files
marked by mike are excluded from instruction scanning.

These sources belong to a machine, not to a pretend project checkout. **Machine ownership
is not a project privacy boundary:** project knowledge searches include machine-wide
sources in the same database, including sources from other machines. Check a result's
machine and source before treating it as instructions for the current project.

There is no dedicated scanner enable/disable switch in this implementation. Turning off
embeddings stops that optional semantic service, not local file indexing or text search.
A missing or unreadable source root keeps its earlier index, so renaming a directory or
changing Claude home is not a reliable way to erase already indexed text. Review
[Privacy](privacy.md#knowledge-sources-and-standing-lessons) before connecting a Claude
home containing material you do not want searchable. These are source-verified behaviors,
not confirmation that your installed release includes or has run this scanner.

For other Markdown sources, use the [project knowledge setup](projects.md).
For database-backed sources on newer builds, follow [Add a searchable knowledge source](settings.md#add-a-searchable-knowledge-source); preview its scope before enabling indexing.

Text search does not itself call Anthropic, but results returned to Claude Code become
tool results in its next request to Anthropic. Treat searching private history as bringing
that history into the current conversation.

Embedding starts disabled in a fresh configuration. Its default address is local, and it
needs an available embedding server before meaning-based search can work. mike refuses a
non-local embedding address unless you turn on **Allow a remote embedding server**; if you
do, text being indexed or searched goes to that server. On builds after alpha.5, if you separately enable reranking,
queries and candidate text go to the configured reranker. Review those destinations in
[Settings](settings.md) and [Privacy](privacy.md), rather than assuming every search stays
on the machine.

## Review what memory did

Open **Memory** in the menu. While mike is running, a background job consolidates the lessons of each project
nightly: it merges near-duplicates, retires stale lessons and archives them. The page
shows what it did, with the evidence behind each step:

- A strip of recent consolidation runs.
- **Topics that may be the same**, for you to join or keep apart; see below.
- **Relationships**: lessons it found to be related, for you to confirm or reject; see below.
- Outcomes: whether corrections fell after a lesson was delivered.
- **Decisions**: every promotion, archive, evaluation and restore, newest first. Filter by
  **Project**, **Session**, **File** or **Action**, then **Apply**; **Clear** resets the
  filters. **Load more decisions** shows older ones.

To undo an archive, find it in **Decisions** and choose **Restore**. This returns the lesson
to the long-term stage and clears its archive and duplicate markers. It does not clear
retirement or supersession, and delivery still depends on scope, eligibility and relevance.
A restored lesson is not guaranteed to appear in the next session.

If the page says **No memory decisions recorded yet**, consolidation has not run or has
nothing to change. A new install shows this until a project has enough lessons. If a
project has no lessons, nothing here is wrong; record one as above.

To remove a lesson outright, ask Claude to call `delete_lesson` with its id from
`list_lessons`. There is no delete button on the page; deleting is permanent, unlike an
archive.

### Decide whether two topics are the same

When mike drafts skills, it puts the lessons of one topic together, so two names for the same topic
split a skill in two. In the same pass it compares the topics of each project. With **Decisions** on it
joins two topics when it is at least 90% sure that they are the same, and asks you from 70%. It also
asks you when both already have a skill. With **Decisions** off it joins topics whose names share most
of their words, without asking.

**Topics that may be the same** has three views: **Waiting**, **Merged** and **Apart**. Open a pair to
read the lessons of both topics, then choose:

- **Same topic** moves the lessons of the first topic to the second.
- **Different topics** moves nothing, and mike does not suggest the pair again.

Under **Merged**, **Undo the merge** moves the lessons back, and mike does not join the two again. A
lesson that was filed somewhere else in the meantime stays where it is.

### Confirm or reject a relation between two lessons

Each relation under **Relationships** shows both lessons in full. Read them, then choose:

- **Confirm** when the relation is right. If it says that one lesson replaces the other, sessions
  stop getting the replaced one. Confirming any other kind only records that it is right.
- **Reject** when it is wrong. The relation is dropped, and both lessons stay as they are.
- **is unrelated**, **says the same again** or another reason after **Reject, because** when you also
  know what is true instead. It rejects the relation and keeps your reason. mike makes no new
  relation from it.

An answer cannot be taken back.

### File a lesson yourself

mike gives each lesson a topic and decides which sessions get it. To change that for a lesson mike
proposed, open it from **What the judge did**. Under **Filing**:

1. Type another topic, or choose who gets the lesson. That is **Only sessions you run yourself**, or **Every
   session**, which includes the ones a program starts.
2. Choose **Save**. The change applies at once.

**Changes to its filing** below it lists what changed, when, and whether you or mike did it. mike may
write a topic differently from how you typed it, and then shows the name it saved. A lesson meant for
one kind of agent can get another topic, but who gets it is fixed. An archived lesson cannot be filed.

### Check search telemetry coverage before judging memory

Search-event use marks, search grades and ranking-tuner outcomes describe the events that
were recorded and eligible for processing, not every lookup a session performed. They are
separate from the supplied-lesson verdicts above. An outer `ask` tool call can perform zero,
one or several inner lookups; its call count is not an expected search-event count.

In source checked at `dfb064e2` on 19 November 2026:

- Conversation search and raw-text search record an event only when a caller value is
  supplied. Knowledge search and similar-turn recall can record without a caller, leaving
  session attribution absent. Recording is asynchronous and needs persistence; a successful
  search response does not itself prove its event was stored.
- The event recorder tries to associate a supplied session with a matching captured tool
  call from the last two minutes, otherwise its newest captured request. Later attribution
  considers existing sessionless events from the last 24 hours, matching the query and
  tool-name suffix to a captured call in the preceding 60 seconds. It cannot recreate an
  event that was never recorded, and an outer tool named `ask` is not automatically a
  matching inner search tool.
- Use marking needs both session and request attribution. The current search-grading query
  selects finalized `search_project_knowledge` events with a session/project, not every
  search type. Tuning then uses grades in its configured lookback window. These eligibility
  rules can make the measured population unrepresentative of everyday session use.

[Issue #420](https://github.com/temet-ai/mike/issues/420) reports missing caller-attributed
lookup telemetry behind `ask`. Its observed counts and proposed fix have not been
independently reproduced or verified as deployed for this guide. Do not conclude that
memory was unused, all searches were absent, or ranking is optimal from a low used share,
missing grades or a `no_change` tuning result alone.

For a specific investigation, compare the outer call with its actual lookup routes, query,
time and verified caller session, then inspect whether corresponding events have session
and request attribution before interpreting use or grade results. Do not invent a caller
UUID to fill a gap. Keep queries and returned content private when sharing diagnostics.

## Turn lessons into skills and rules

When a project has two or more accepted lessons on the same topic, mike can draft a Claude
Code skill from them. Open **Skills** in the menu, or <http://localhost:9990/skills>.

1. Choose a project on the left. Each shows how many skills have shipped out of its cap
   (12 by default, **Most learned skills per project**) and how many wait on you.
2. Under the project, choose how mike ships skills: **Ask me first** (the default) or
   **Ship when it passes review**.
3. Open a skill to read its text, the lessons behind it and its revisions. In a project set
   to ask first, choose **Approve** to write it into the project's `.claude/skills` folder
   or **Reject** to refuse it. **Restore** brings back one you rejected.

Some lessons suit a standing rule for certain files, or an instruction for one of your own
agents, rather than a skill. They appear on **Proposals**, <http://localhost:9990/proposals>,
with the file they would go in and the text they would add. Choose **Accept** or **Decline**, or one of
the reasons after **Decline, because it is**, such as **not for this file**, which declines it and keeps
your reason. **Undo decision** makes it wait again.
mike never writes a proposal into a project on its own. Until you accept one, sessions get the
lesson like any other.

Both pages are empty until a project has lessons to draw on: **No learned skills yet** and
**No proposals yet**. Drafting skills is part of the same background pass as lesson
proposals. It calls a model provider, so it does nothing until one is set up and both the
`judge_lessons` and **Steerer** switches are on; see the table below.

## Diagnostic reminders

mike scans each response for 19 patterns in five groups: justifying shortcuts, deflecting
blame, avoiding work, faking understanding and overselling. Hits show on the request page
and on [flagged responses](flagged-responses.md) whether or not reminders are on. With the
**Project reminders** switch on, mike adds a reminder built from the previous request's hits to a
later request. The scan is local.

## Scheduled jobs on an installed mike

Besides that built-in job, mike runs scheduled jobs through scripts or built-in commands. They are listed in the **Scheduled jobs** panel on the home page, with when each last ran and a **Run now** button. Which ones can run depends on how mike was installed.

Current post-alpha.5 source builds support these five jobs on installed mike (Homebrew, mise or an archive). If the job’s script exists, it is used; otherwise the scheduler invokes the running mike executable with the corresponding subcommand:

| Job | What it does |
|---|---|
| `learning_promote` | Runs `mike learning promote` hourly overnight. It writes the lessons that should always apply to `.claude/rules/mike-lessons.md` in your project folder, each tagged `[lesson:<id> rev:<n>]`, and installs skills there. Embedding-based coverage can leave out a lesson already represented in your own `CLAUDE.md`, `AGENTS.md` or rules files; see [lesson routes](#check-which-route-a-lesson-takes). |
| `learning_audit` | Runs `mike learning-audit` weekly: reviews last week's sessions, lessons and tool use and writes a report under `artifacts/learning-audit`. |
| `lesson_relations` | Finds lessons that repeat or contradict each other, daily, before consolidation. |
| `decisions_loop` | Runs `mike decisions loop` to score decision points and record findings. Its hourly check runs only when no run has finished in the last 24 hours. |

None of them needs Python or `psql`; they run mike's own commands. If a job fails, its row in the panel says what to check. `lessons_commit`, `memory_review`, `kit_reviews` and `usage_audit` work on a mike source checkout. On an installed mike they show "needs a mike source checkout" and are not scheduled; that is expected, and nothing is wrong.

`mike doctor` has a `scheduled_jobs` line that says how many jobs can run here and names the ones that need a checkout. A missing wrapper does not prevent the scheduler from launching the five jobs above when their built-in fallback is available; the command can still fail its own prerequisites. Other script-only jobs still need their scripts and, where indicated, a source checkout.

### Promotion started, but did it finish?

The scheduler's built-in fallback only selects an executable; it does not prove promotion
succeeded. In current post-alpha.5 source, `mike learning promote` also needs a database,
machine identity and a discoverable Mike scripts root. It checks `MIKE_SCRIPTS_ROOT` first,
then working-directory and executable ancestors and package share folders, then checkouts
registered to this machine. Automatic discovery recognizes a root containing
`scripts/tool-reuse` or `scripts/learning-promote`. If discovery fails, point
`MIKE_SCRIPTS_ROOT` at the real folder containing `scripts/`, not at the scripts directory
itself. This helper root is separate from the project checkout receiving generated rules.

Inspect the run's output and exit code. On builds with the promotion alarm handling,
exit **3** means it finished and left at least one file alone, and exit **4** means it
replaced or removed at least one changed file, kept the old text, and left none alone. The
scheduler reports both as an alarm rather than a failed command, and names the files. Other
nonzero exits remain failures. The JSON output lists the files under `conflicts` and
`replaced`; an applied run also saves its report to
`~/.local/state/mike-learning-promotion/latest.json`. A dry run does not update that saved
report. Match the report to the run rather than trusting an older file.

A run that raises either alarm has still written its other files. See
[scheduled-job troubleshooting](troubleshooting.md#check-a-scheduled-job).

### Files mike wrote that changed

Every lesson and skill file mike writes holds the line `<!-- mike-learning-generated:v1 -->`. That line
decides what a run does with a file whose text has changed:

| The file | What the run does | Exit code |
|---|---|---|
| Holds the line | Copies the changed text to `~/.local/state/mike-learning-promotion/retired/`, then writes the current file, or removes it when no lesson needs it any more. `replaced` names the file, and `old_text` is the path of the copy. | 4 |
| Does not hold the line | Leaves the file as it is and names it under `conflicts` on every run. | 3 |
| Holds the line, but could not be copied or written | Leaves the file as it is and gives the reason under `conflicts`. | 3 |

To change what a lesson says, change the lesson in mike; an edit in the file is replaced on
the next run. If you made such an edit, open the copy to get your text back.

To keep a file as your own, take the line out. Mike then stops updating it, so its lessons
can go stale. To hand the file back, put the line in again, or move the file away; the next
run writes the current one. Older builds wrote some skill reference files without the line,
and those are named under `conflicts` when their skill changes.

## What is on in a fresh install

These are the defaults before any preset is applied.

| Part | Default | Changes what Anthropic receives | Text leaves your machine |
|---|---|---|---|
| Storing lessons from `<mem:update>` tags (**Harvester**) | On | No | No |
| Nightly consolidation of lessons (**Lesson worker**) | On | No | No |
| Project knowledge text search | Available with the database | Results enter the requesting session's next request | Yes, when Claude Code sends those tool results to Anthropic |
| Embedding | Off in a fresh configuration | No | Text goes to the configured server when enabled; the default address is local |
| Session lessons (**Inject lessons**) | Off | Yes, adds lesson context | Yes, in the request to Anthropic |
| Session lessons that open with a situation (**Inject lessons** and **Decisions**) | Off | Yes, adds lesson context | Yes, in the request to Anthropic, and to the decision model for the question |
| Recall (**Recall from project memory**) | Off | Yes, adds lesson context | Yes, in the request to Anthropic |
| Subagent lessons (**Agent lessons**) | Off | Yes, adds lesson context | Yes, in the request to Anthropic |
| Diagnostic reminders (**Project reminders**) | Off | Yes, adds a reminder block | Yes, in the request to Anthropic |
| Lesson proposals and skill drafting (`judge_lessons`, needs **Steerer** on) | Off | No | Yes, to your model provider |
| Project lesson review (`judge_lessons`) | Off | No | Yes, to your model provider |

A model-backed part does nothing until you choose a provider with `mike setup models`, and
a part whose provider is not available does not fall back to another. See [the
judge](judge.md) for the providers.

## When memory is not working

| What you see | Why | What to do |
|---|---|---|
| Lessons are stored but no delivery is visible | Delivery may be off, the project or persona scope may differ, or no eligible lesson matched | Check **Inject lessons**, the project path, the lesson's stage and scope, then use a relevant prompt in a new session; inspect delivery evidence rather than whether Claude mentions the rule |
| A lesson that opens with "When ..." or that mike reworded is never given | The decision model did not say that the prompt comes to its situation, or **Decisions** is off or its model cannot be reached | [Switch decisions on](decisions.md#switch-decisions-on), then use a prompt whose work comes to that situation |
| An old rule still appears in a lesson list but is not injected | It may be retired, superseded or not yet eligible for delivery | Inspect its metadata; storing and listing a rule does not guarantee automatic delivery |
| A running session ignores a delivery-setting change | Delivery settings apply to new sessions | Start a new session |
| Recall answers **Nothing is stored for the topic** | The topic written in the tag has no lessons. mike names up to three of the nearest topics that have some | Use one of those names, or check the topic with `list_lessons` |
| A `<mem:update>` tag stores nothing | The tag was malformed or the harvester is off | Check the tag has `topic="…"` and a closing `</mem:update>`, and the **Harvester** switch |
| **No memory decisions recorded yet** | Consolidation has not changed anything | Nothing to do; it fills as lessons accumulate |
| Skills or Proposals page is empty | No project has enough lessons, or no provider | Record lessons, set up a provider, switch on `judge_lessons` and **Steerer** |

Next, see how a lesson is judged and steered in [steering](steering.md), or rewrite what is
sent with [filters](filters.md).
