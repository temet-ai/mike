# Injected blocks repeats

Read this when a review or question asks why requests.injected_blocks shows repeated protocol or briefing blocks.

Repeats in `requests.injected_blocks` are usually not restarts or injector misfires. First check `repeat_of_request_id = request_id` at the session's first request. If true, the session was resumed or forked: its history and the tether-placed tail both carry the protocol or briefing block, so it legitimately appears again.

Evidence: on 5 Dec 2026, 110 of 118 daily repeats were resumed or forked sessions, not restarts. Run this check before concluding anything is wrong, and report the split (resumed/forked vs genuine) with counts. Only the remainder (8 of 118 that day) needs further investigation. This is a question about request data, not about Wright's problem queue.

Lessons: 3899.
