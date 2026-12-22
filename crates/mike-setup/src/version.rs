pub fn version_line() -> String {
    let build = crate::change_log::current_build();
    let dirty = if build.dirty { "-dirty" } else { "" };
    format!(
        "mike {} ({}{dirty}, built {})",
        env!("CARGO_PKG_VERSION"),
        build.sha_short,
        build.built_at
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_line_names_the_version_and_the_commit() {
        let line = version_line();
        assert!(line.starts_with("mike "), "{line}");
        assert!(line.contains(env!("CARGO_PKG_VERSION")), "{line}");
        assert!(
            line.contains(crate::change_log::current_build().sha_short),
            "{line}"
        );
    }
}
