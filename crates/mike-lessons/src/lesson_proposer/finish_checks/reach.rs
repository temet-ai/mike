use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Reach {
    pub project_id: i64,
    pub shared: bool,
}

impl Reach {
    pub fn of(projects: &[i64], no_project: i64) -> Self {
        let project_id = projects
            .iter()
            .copied()
            .find(|id| *id != no_project)
            .unwrap_or(no_project);
        Self {
            project_id,
            shared: project_id == no_project || projects.iter().any(|id| *id != project_id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Reach;

    const NO_PROJECT: i64 = 1;

    #[test]
    fn of_one_project_stays_there() {
        let expected = Reach {
            project_id: 7,
            shared: false,
        };
        assert_eq!(Reach::of(&[7], NO_PROJECT), expected);
        assert_eq!(Reach::of(&[7, 7, 7], NO_PROJECT), expected);
    }

    #[test]
    fn of_two_projects_is_shared_from_the_first() {
        let expected = Reach {
            project_id: 7,
            shared: true,
        };
        assert_eq!(Reach::of(&[7, 8, 7], NO_PROJECT), expected);
    }

    #[test]
    fn of_a_session_without_a_project_is_shared() {
        for projects in [vec![7, NO_PROJECT], vec![NO_PROJECT, 7]] {
            let expected = Reach {
                project_id: 7,
                shared: true,
            };
            assert_eq!(Reach::of(&projects, NO_PROJECT), expected);
        }
        let nowhere = Reach {
            project_id: NO_PROJECT,
            shared: true,
        };
        assert_eq!(Reach::of(&[NO_PROJECT, NO_PROJECT], NO_PROJECT), nowhere);
    }
}
