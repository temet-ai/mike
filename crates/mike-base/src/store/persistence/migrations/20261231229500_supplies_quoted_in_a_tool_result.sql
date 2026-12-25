-- mike#730, mike#1024: these rows record no supply. Each session had printed the lines, from a table of
-- supplied items, a captured request or a test file, and the recorder took them in the tool result for
-- lines tether had added. For each row, the request it names holds the line only as such a quote.
-- Verdicts on the rows go with them.
SET LOCAL lock_timeout = '5s';

DELETE FROM memory.supplied_items i
 USING (VALUES
        (22195, 1294502, 'shared:operator-relayed-mail'),
        (22196, 1294502, 'deploy'),
        (22197, 1294502, 'temet-flow'),
        (22198, 1294502, 'memory-review'),
        (22199, 1294502, 'mike-db-tests'),
        (22200, 1294502, 'issue-to-merge-pipeline'),
        (22201, 1294502, 'paid-settings'),
        (22202, 1294502, 'wright'),
        (22303, 1308157, 'shared:operator-relayed-mail'),
        (22304, 1308157, 'deploy'),
        (22305, 1308157, 'temet-flow'),
        (22306, 1308157, 'memory-review'),
        (22307, 1308157, 'mike-db-tests'),
        (22308, 1308157, 'issue-to-merge-pipeline'),
        (22309, 1308157, 'paid-settings'),
        (22310, 1308157, 'wright'),
        (22418, 1318728, 'mike-db-tests'),
        (22419, 1318728, 'shared:operator-relayed-mail'),
        (22420, 1318728, 'paid-settings'),
        (22421, 1318728, 'wright'),
        (22422, 1318728, 'deploy'),
        (22423, 1318728, 'issue-to-merge-pipeline'),
        (22424, 1318728, 'temet-flow'),
        (22427, 1318731, 'mike-db-tests'),
        (22428, 1318731, 'shared:operator-relayed-mail'),
        (22429, 1318731, 'paid-settings'),
        (22430, 1318731, 'issue-to-merge-pipeline'),
        (22431, 1318731, 'deploy'),
        (22433, 1318743, 'deploy'),
        (22454, 1319170, 'deploy'),
        (22455, 1319170, 'issue-to-merge-pipeline'),
        (22456, 1319170, 'temet-flow'),
        (22457, 1319170, 'mike-db-tests'),
        (22458, 1319170, 'shared:operator-relayed-mail'),
        (22459, 1319170, 'paid-settings'),
        (22460, 1319170, 'wright'),
        (22461, 1319170, 'memory-review')
       ) AS quoted (id, request_id, topic)
 WHERE i.id = quoted.id AND i.request_id = quoted.request_id
   AND i.item_kind = 'topic' AND i.topic = quoted.topic;

DELETE FROM memory.supplied_items i
 USING (VALUES
        (22204, 1294598, 5065),
        (22432, 1318732, 2246),
        (22521, 1319807, 2246),
        (22522, 1319807, 1),
        (22523, 1319817, 4098)
       ) AS quoted (id, request_id, lesson_id)
 WHERE i.id = quoted.id AND i.request_id = quoted.request_id
   AND i.item_kind = 'lesson' AND i.lesson_id = quoted.lesson_id;
