use regex::RegexBuilder;

const SIZE_LIMIT: usize = 4_000_000;

pub fn bounded_regex(pattern: &str) -> RegexBuilder {
    let mut builder = RegexBuilder::new(pattern);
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
}
