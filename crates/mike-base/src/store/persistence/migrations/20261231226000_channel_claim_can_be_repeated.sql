-- A channel claim stamps channel_delivered_at before its answer is sent. When that answer is lost (mike
-- is killed or stops before the request is done, or the connection drops) the mail reads as delivered
-- and no path sends it again. mike-mcp now names each claim and repeats one it got no answer to under
-- the same name, and this column lets the repeat find what the first try stamped.
SET LOCAL lock_timeout = '2s';

ALTER TABLE mailbox.messages ADD COLUMN channel_claim uuid;

COMMENT ON COLUMN mailbox.messages.channel_claim IS
    'The claim_id of the channel claim that last stamped channel_delivered_at, chosen by mike-mcp. The same claim_id gets the row again, so a claim whose answer was lost can be repeated; any other claim does not, unless the row was released first (channel_delivered_at NULL). NULL when the row was never claimed by a channel, or by a mike-mcp that names no claim.';
