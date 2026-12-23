const NOT_IN_A_REF: [char; 8] = [' ', '~', '^', ':', '?', '*', '[', '\\'];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchName(String);

impl BranchName {
    pub fn parse(name: &str) -> Result<Self, String> {
        if accepted_by_git(name) {
            Ok(Self(name.to_owned()))
        } else {
            Err(format!("`{name}` is not a branch name git accepts"))
        }
    }

    pub fn reference(&self) -> String {
        format!("refs/heads/{}", self.0)
    }

    pub fn on_origin(&self) -> String {
        format!("refs/remotes/origin/{}", self.0)
    }
}

fn accepted_by_git(name: &str) -> bool {
    !name.starts_with('-')
        && name != "@"
        && name != "HEAD"
        && !name.ends_with('.')
        && !name.contains("..")
        && !name.contains("@{")
        && !name
            .chars()
            .any(|c| c.is_control() || NOT_IN_A_REF.contains(&c))
        && name
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock"))
}

#[cfg(test)]
mod tests {
    use super::BranchName;

    #[test]
    fn parse_a_branch_git_accepts_gives_its_full_reference() {
        for name in ["main", "claude/fix-1", "release/2026.12", "a@b", "é", "x-"] {
            assert_eq!(
                BranchName::parse(name).map(|branch| branch.reference()),
                Ok(format!("refs/heads/{name}"))
            );
        }
        assert_eq!(
            BranchName::parse("main").map(|branch| branch.on_origin()),
            Ok("refs/remotes/origin/main".to_owned())
        );
    }

    #[test]
    fn parse_an_option_a_refspec_or_a_malformed_name_is_refused() {
        for name in [
            "",
            " main",
            "main\n",
            "-",
            "--tags",
            "-f",
            "main:other",
            "+main:other",
            "a b",
            "a..b",
            "a@{1}",
            "@",
            "HEAD",
            "/a",
            "a/",
            "a//b",
            ".a",
            "a/.b",
            "a.lock",
            "a.lock/b",
            "a.",
            "a~1",
            "a^",
            "a?",
            "a*",
            "a[",
            "a\\b",
            "a\nb",
            "a\u{7f}",
        ] {
            assert!(BranchName::parse(name).is_err(), "{name:?} was accepted");
        }
    }
}
