pub fn json_width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

fn char_width(c: char) -> usize {
    match c {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
        c if c < ' ' => 6,
        _ => 1,
    }
}

pub fn shortened(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if json_width(&line) <= max {
        return line;
    }
    let mut kept = String::new();
    let mut width = 1;
    for c in line.chars() {
        width += char_width(c);
        if width > max {
            break;
        }
        kept.push(c);
    }
    let mut kept = kept.trim_end().to_owned();
    kept.push('…');
    kept
}

pub fn chars(text: &str) -> usize {
    text.chars().count()
}

pub fn ids(list: &[i64]) -> String {
    list.iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortened_text_fits_its_limit_in_json_form() -> anyhow::Result<()> {
        for text in ["plain words ".repeat(40), "\"a\\b\" ".repeat(60)] {
            let cut = shortened(&text, 120);
            let json = serde_json::to_string(&cut)?;
            assert!(chars(&json) - 2 <= 120, "{json}");
            assert!(cut.ends_with('…'));
        }
        assert_eq!(shortened("  two\nlines ", 120), "two lines");
        Ok(())
    }
}
