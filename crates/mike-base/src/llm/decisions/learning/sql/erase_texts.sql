-- Replaced and withdrawn texts go in the trigger on decisions.learning_examples.
UPDATE decisions.learning_texts
   SET ask = NULL, erased_at = now(), erased_why = 'expired'
 WHERE ask IS NOT NULL AND expires_at <= now()
