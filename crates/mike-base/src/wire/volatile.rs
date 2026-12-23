use regex::RegexSet;

#[derive(Debug, Clone)]
pub struct VolatilePattern {
    pub id: i64,
    pub name: String,
    pub pattern: RegexSet,
    pub applies_to_block_index: u8,
    pub enabled: bool,
}

pub fn strip_volatile_lines(text: &str, patterns: &[VolatilePattern], block_index: u8) -> String {
    if !patterns
        .iter()
        .any(|p| p.enabled && p.applies_to_block_index == block_index)
    {
        return text.to_string();
    }

    let mut kept: Vec<&str> = Vec::new();
    for raw_line in text.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let drop = patterns.iter().any(|p| {
            p.enabled && p.applies_to_block_index == block_index && p.pattern.is_match(line)
        });
        if !drop {
            kept.push(line);
        }
    }
    kept.join("\n")
}
