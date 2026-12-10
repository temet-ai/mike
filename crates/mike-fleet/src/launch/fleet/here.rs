use std::path::Path;

use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet::FleetRow;
use crate::store::persistence::fleet_repo::FleetPersist as _;

pub fn checkout_present(project_path: &str) -> bool {
    Path::new(project_path).is_dir()
}

pub async fn fleets_here(persist: &PersistHandle, fleets: Vec<FleetRow>) -> Vec<FleetRow> {
    let mut placed = Vec::with_capacity(fleets.len());
    for fleet in fleets {
        match persist.fleet().fleet_folder(&fleet).await {
            Ok(folder) => placed.push((fleet, folder)),
            Err(error) => {
                tracing::debug!(fleet = %fleet.slug, %error, "fleet is not on this machine")
            }
        }
    }
    on_this_machine(placed, checkout_present)
}

pub fn on_this_machine(
    fleets: Vec<(FleetRow, String)>,
    present: impl Fn(&str) -> bool,
) -> Vec<FleetRow> {
    fleets
        .into_iter()
        .filter(|(_, folder)| present(folder))
        .map(|(fleet, _)| fleet)
        .collect()
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use serde_json::json;
    use uuid::Uuid;

    use super::*;

    fn fleet(slug: &str, project_path: &str) -> (FleetRow, String) {
        let row = FleetRow {
            id: 1,
            fleet_uuid: Uuid::new_v4(),
            slug: slug.to_string(),
            display_path: project_path.to_string(),
            project_id: None,
            location_uuid: None,
            state: "running".to_string(),
            definition: json!({}),
            missing: json!([]),
            run_id: Some(format!("run-{slug}")),
            start_report: None,
            created_by: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            ready_at: None,
            started_at: None,
            finished_at: None,
        };
        (row, project_path.to_string())
    }

    #[test]
    fn a_fleet_whose_checkout_is_on_another_machine_is_left_to_that_machine() {
        let fleets = vec![
            fleet("on-the-mac", "/Users/someone/projects/app"),
            fleet("on-this-host", "/srv/projects/app"),
        ];

        let kept = on_this_machine(fleets, |path| path == "/srv/projects/app");

        let slugs: Vec<&str> = kept.iter().map(|f| f.slug.as_str()).collect();
        assert_eq!(slugs, vec!["on-this-host"]);
    }

    #[test]
    fn a_folder_that_does_not_exist_here_is_not_present() -> std::io::Result<()> {
        assert!(!checkout_present(
            "/no-such-folder-on-any-machine/mike-fleet-here-test"
        ));
        let present = tempfile::tempdir()?;
        assert!(checkout_present(present.path().to_string_lossy().as_ref()));
        Ok(())
    }
}
