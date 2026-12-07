SELECT machine_uuid AS "machine_uuid!",
       name AS "name!",
       name_source AS "name_source!",
       host_name,
       version AS "version!",
       boot_id,
       build_sha,
       build_version,
       started_at,
       heartbeat_at,
       heartbeat_age_secs,
       up AS "up!",
       up_basis AS "up_basis!",
       caps_known AS "caps_known!",
       capabilities AS "capabilities!: Json<Capabilities>",
       roles AS "roles!",
       sidecar_version,
       sidecar_seen_at,
       sidecar_up AS "sidecar_up!"
  FROM state.machine_now
 WHERE $1::uuid IS NULL OR machine_uuid = $1
 ORDER BY lower(name)
