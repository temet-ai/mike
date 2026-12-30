-- Nothing reads these since #1203: a fitted model goes in use once it is fitted, without a least
-- gain, a comparison of timings, or a second look at the examples it was tested on.
SET LOCAL lock_timeout = '10s';

DROP FUNCTION decisions.learning_proof_changed(bigint);

ALTER TABLE decisions.learning_policies
    DROP COLUMN min_gain,
    DROP COLUMN speed_margin;
