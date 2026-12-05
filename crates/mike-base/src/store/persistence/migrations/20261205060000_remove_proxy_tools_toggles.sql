-- mike no longer declares its own tools into requests: tether serves mike_session_roster from a
-- session's first request, so nothing reads the proxy_tools or client_serves_proxy_tools toggles.
-- Their rows go; captured manifests and response_intercepts rows stay, as captured.

SET LOCAL lock_timeout = '10s';

DELETE FROM config.feature_toggles
WHERE key IN ('proxy_tools', 'client_serves_proxy_tools');
