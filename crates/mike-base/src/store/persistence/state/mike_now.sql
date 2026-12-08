SELECT machine_uuid, name, up, up_basis, boot_id, boot_generation, build_version, build_sha,
       started_at, stopped_at, heartbeat_at, db_tier, binary_migration_max, ledger_max,
       ledger_ahead, settings_version, settings_loaded_at, generation_now, settings_behind,
       restart_pending, listener, listener_since, last_notice_at, feed, feed_since, known_roles,
       expected_workers, role_counts, links, dependencies, limiter_windows, spend_today,
       spend_today_usd, spend_ceiling_usd
  FROM state.mike_now
 WHERE $1::uuid IS NULL OR machine_uuid = $1
 ORDER BY name, machine_uuid
