# Mike secrets and restart

Read this when OPENROUTER_API_KEY changes or you must restart mike.service.

When OPENROUTER_API_KEY changes in your shell secrets file:
1. Copy the new value into `~/.config/mike/openrouter.env`. The service reads that file, not the shell secrets file, so without the copy it keeps the old key.
2. Restart mike.service.
3. Confirm the service came back up and a request works.

Don't print the key value in logs or replies.

Lessons: 3063.
