-- mike#730: sixteen topic rows record no supply. Two daily memory reviews printed the table of
-- supplied items, and the recorder took the topic lines in that tool result for lines tether had
-- added. All 118 requests of the two sessions were read: the lines stand only in tool results, and
-- mike added no memory note. Verdicts on the rows go with them.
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
        (22310, 1308157, 'wright')
       ) AS quoted (id, request_id, topic)
 WHERE i.id = quoted.id AND i.request_id = quoted.request_id
   AND i.item_kind = 'topic' AND i.topic = quoted.topic;
