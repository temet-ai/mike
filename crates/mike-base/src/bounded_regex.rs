use regex::RegexSetBuilder;

const SIZE_LIMIT: usize = 4_000_000;

pub fn bounded_regex(pattern: &str) -> RegexSetBuilder {
    let mut builder = RegexSetBuilder::new([pattern]);
    builder.size_limit(SIZE_LIMIT).dfa_size_limit(SIZE_LIMIT);
    builder
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_regex_pattern_that_grows_when_compiled_is_refused() {
        assert!(
            bounded_regex("(?:(?:(?:a?){99}){99}){9}b")
                .build()
                .is_err_and(|e| matches!(e, regex::Error::CompiledTooBig(SIZE_LIMIT)))
        );
    }

    #[test]
    fn bounded_regex_usual_pattern_matches() -> Result<(), regex::Error> {
        let pattern = bounded_regex(r"^\s*Today's date is \d{4}-\d{2}-\d{2}\.?$").build()?;
        assert!(pattern.is_match("Today's date is 2026-01-02."));
        assert!(!pattern.is_match("Today's date is unknown"));
        assert!(bounded_regex(r"(?:\w{1,40}\s+)+").build()?.is_match("one "));
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn bounded_regex_pattern_with_many_groups_takes_no_more_room_than_one_without()
    -> anyhow::Result<()> {
        let pattern = format!(r"{}\b(?:(?:a?){{99}}){{100}}[bc]", "()".repeat(235));
        let regex = bounded_regex(&pattern).build()?;
        let before = peak_megabytes()?;
        assert!(!regex.is_match(&format!("é{}", "a".repeat(200))));
        let grown = peak_megabytes()? - before;
        assert!(grown < 100, "{grown} MB");
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn peak_megabytes() -> anyhow::Result<u64> {
        let status = std::fs::read_to_string("/proc/self/status")?;
        let peak = status
            .lines()
            .find_map(|line| line.strip_prefix("VmHWM:"))
            .and_then(|rest| rest.split_whitespace().next())
            .ok_or_else(|| anyhow::anyhow!("no VmHWM"))?;
        Ok(peak.parse::<u64>()? / 1024)
    }
}
