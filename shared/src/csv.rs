//! CSV in and out (RFC 4180), shared by the server and the browser.
//! - `parse` reads a whole file: quoted fields, doubled quotes, commas and line breaks inside quotes,
//!   a UTF-8 byte order mark, CRLF or LF, rows of different lengths.
//! - `cell` writes one field with the spreadsheet formula guard, and `unguard` takes that guard off again.

/// The largest file an import accepts (512 KiB).
pub const MAX_BYTES: usize = 512 * 1024;
/// The most data rows an import accepts (the header not counted).
pub const MAX_ROWS: usize = 1000;
/// The longest single field.
pub const MAX_FIELD: usize = 2000;

/// The rows of a CSV text, each a list of fields. Blank lines are skipped.
pub fn parse(text: &str) -> Result<Vec<Vec<String>>, String> {
    if text.len() > MAX_BYTES {
        return Err(format!("The file is larger than {} KB. Split it into smaller files.", MAX_BYTES / 1024));
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    let mut line = 1;
    let end_row = |row: &mut Vec<String>, field: &mut String, rows: &mut Vec<Vec<String>>| {
        row.push(std::mem::take(field));
        let r = std::mem::take(row);
        if !(r.len() == 1 && r[0].is_empty()) {
            rows.push(r);
        }
    };
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => quoted = false,
                c => {
                    if c == '\n' {
                        line += 1;
                    }
                    field.push(c);
                }
            }
        } else {
            match c {
                '"' if field.is_empty() => quoted = true,
                ',' => row.push(std::mem::take(&mut field)),
                '\r' if chars.peek() == Some(&'\n') => {}
                '\r' | '\n' => {
                    line += 1;
                    end_row(&mut row, &mut field, &mut rows);
                }
                c => field.push(c),
            }
        }
        // Bytes here (a character is at most 4); characters are counted once per field below.
        if field.len() > MAX_FIELD * 4 {
            return Err(format!("Line {line} has a field longer than {MAX_FIELD} characters."));
        }
    }
    if quoted {
        return Err(format!("A quoted field that starts before line {line} is never closed."));
    }
    end_row(&mut row, &mut field, &mut rows);
    if rows.len() > MAX_ROWS + 1 {
        return Err(format!("The file has more than {MAX_ROWS} rows. Split it into smaller files."));
    }
    if let Some(i) = rows.iter().position(|r| r.iter().any(|f| f.chars().count() > MAX_FIELD)) {
        return Err(format!("Row {} has a field longer than {MAX_FIELD} characters.", i + 1));
    }
    Ok(rows)
}

/// One CSV field: a spreadsheet would run a text that starts with `=`, `+`, `-`, `@`, a tab or a carriage
/// return as a formula, so such a text gets a leading `'`; then quoting for commas, quotes and line breaks.
pub fn cell(text: &str) -> String {
    let guarded = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{text}") } else { text.to_string() };
    if guarded.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

/// Takes off the guard `cell` adds, so a downloaded file imports back as it was.
pub fn unguard(text: &str) -> &str {
    match text.strip_prefix('\'') {
        Some(rest) if rest.starts_with(['=', '+', '-', '@', '\t', '\r']) => rest,
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quotes_line_breaks_bom_and_ragged_rows() {
        let text = "\u{feff}code,name\r\nA1,\"Slab, ground\"\r\nB2,\"say \"\"hi\"\"\"\n\nC3,\"two\nlines\",extra\nD4";
        let rows = parse(text).unwrap();
        assert_eq!(rows[0], vec!["code", "name"], "the byte order mark is dropped");
        assert_eq!(rows[1], vec!["A1", "Slab, ground"]);
        assert_eq!(rows[2], vec!["B2", "say \"hi\""]);
        assert_eq!(rows[3], vec!["C3", "two\nlines", "extra"], "blank line skipped, ragged row kept");
        assert_eq!(rows[4], vec!["D4"], "a last line without a line break");
        assert_eq!(rows.len(), 5);
    }

    #[test]
    fn refuses_what_it_cannot_read_safely() {
        assert!(parse("a,\"open\nb").unwrap_err().contains("never closed"));
        assert!(parse(&"x".repeat(MAX_BYTES + 1)).unwrap_err().contains("larger than"));
        assert!(parse(&"x\n".repeat(MAX_ROWS + 2)).unwrap_err().contains("more than"));
        assert!(parse(&"y".repeat(MAX_FIELD + 1)).unwrap_err().contains("longer than"));
        assert_eq!(parse(&"x\n".repeat(MAX_ROWS + 1)).unwrap().len(), MAX_ROWS + 1, "a header and the most rows");
    }

    #[test]
    fn cells_guard_formulas_and_round_trip() {
        assert_eq!(cell("Cement"), "Cement");
        assert_eq!(cell("Nails, 3 inch"), "\"Nails, 3 inch\"");
        assert_eq!(cell("=SUM(A1)"), "'=SUM(A1)");
        assert_eq!(cell("=1,2"), "\"'=1,2\"", "guarded first, then quoted");
        for text in ["=HYPERLINK(\"x\")", "+1", "-A", "@cmd", "plain", "'quoted", "a,\"b\"\nc"] {
            let line = format!("{}\n", cell(text));
            assert_eq!(unguard(&parse(&line).unwrap()[0][0]), text, "{text}");
        }
    }
}
