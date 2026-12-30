use super::{Document, Kind, MAX_COLUMNS, MAX_ROWS, Output, Table};

pub fn looks_like_csv(input: &str) -> bool {
    let mut quoted = false;
    for c in input.chars() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => return true,
            _ => {}
        }
    }
    false
}

#[derive(PartialEq)]
enum State {
    Start,
    Bare,
    Quoted,
    AfterQuote,
}

fn records(input: &str) -> Result<Vec<Vec<String>>, String> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut state = State::Start;
    let (mut line, mut column, mut quote_line) = (1, 1, 1);
    let mut cells = 0;
    let mut chars = input.chars().peekable();
    let mut end_row = |row: &mut Vec<String>| -> Result<(), String> {
        if let Some(first) = rows.first()
            && first.len() != row.len()
        {
            return Err(format!(
                "Record {} has {} fields; expected {}. Quote commas inside values.",
                rows.len() + 1,
                row.len(),
                first.len()
            ));
        }
        cells += row.len();
        if cells > 100_000 {
            return Err("CSV is limited to 100,000 cells. Try a smaller sample.".into());
        }
        rows.push(std::mem::take(row));
        Ok(())
    };
    while let Some(c) = chars.next() {
        let newline = matches!(c, '\r' | '\n');
        let crlf = c == '\r' && chars.next_if_eq(&'\n').is_some();
        if state == State::Quoted {
            if c == '"' {
                state = State::AfterQuote;
            } else {
                field.push(c);
                if crlf {
                    field.push('\n');
                }
            }
        } else if c == ',' || newline {
            row.push(std::mem::take(&mut field));
            if newline {
                end_row(&mut row)?;
            } else if row.len() >= 4096 {
                return Err("CSV is limited to 4,096 columns.".into());
            }
            state = State::Start;
        } else if c == '"' {
            match state {
                State::Start => {
                    quote_line = line;
                    state = State::Quoted;
                }
                State::AfterQuote => {
                    field.push('"');
                    state = State::Quoted;
                }
                _ => {
                    return Err(format!(
                        "Unexpected quote at line {line}, column {column}. Quote the entire field and double embedded quotes."
                    ));
                }
            }
        } else if state == State::AfterQuote {
            return Err(format!(
                "Expected a comma or line break after the closing quote at line {line}, column {column}."
            ));
        } else {
            field.push(c);
            state = State::Bare;
        }
        if newline {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    if state == State::Quoted {
        return Err(format!(
            "Unclosed quoted field starting at line {quote_line}."
        ));
    }
    if state != State::Start || !row.is_empty() || input.is_empty() {
        row.push(field);
        end_row(&mut row)?;
    }
    Ok(rows)
}

fn render(rows: &[Vec<String>], quote_all: bool) -> String {
    let mut out = String::new();
    for (r, row) in rows.iter().enumerate() {
        if r > 0 {
            out.push_str("\r\n");
        }
        for (c, field) in row.iter().enumerate() {
            if c > 0 {
                out.push(',');
            }
            if quote_all
                || field.contains([',', '\r', '\n', '"'])
                || (row.len() == 1 && field.is_empty())
            {
                out.push('"');
                out.push_str(&field.replace('"', "\"\""));
                out.push('"');
            } else {
                out.push_str(field);
            }
        }
    }
    out
}

pub fn parse(input: &str) -> Result<Document, String> {
    let mut rows = records(input)?;
    let count = rows.len();
    let columns = rows[0].len();
    let outputs = vec![
        Output::new("Format", render(&rows, true), "csv"),
        Output::new("Compact", render(&rows, false), "csv"),
        Output::new(
            "JSON rows",
            serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())?,
            "json",
        ),
    ];
    rows.truncate(MAX_ROWS);
    for row in &mut rows {
        row.truncate(MAX_COLUMNS);
    }
    let table = Table {
        headers: (1..=columns.min(MAX_COLUMNS))
            .map(|n| format!("Column {n}"))
            .collect(),
        rows,
        limited: count > MAX_ROWS || columns > MAX_COLUMNS,
    };
    Ok(Document {
        kind: Kind::Csv,
        summary: format!("{count} records × {columns} fields"),
        table,
        outputs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_forms_preserve_quoted_commas_quotes_line_breaks_unicode_and_empty_cells() {
        let input =
            "item,body,tail\r\n\"A,B\",\"a \"\"quote\"\"\r\nand λ\",\r\n\"\", untrimmed ,x\n";
        let doc = parse(input).unwrap();
        assert_eq!(doc.table.rows[1], ["A,B", "a \"quote\"\r\nand λ", ""]);
        assert_eq!(doc.table.rows[2], ["", " untrimmed ", "x"]);
        for output in &doc.outputs[..2] {
            assert_eq!(records(&output.text).unwrap(), doc.table.rows);
        }
        assert_eq!(
            serde_json::from_str::<Vec<Vec<String>>>(&doc.outputs[2].text).unwrap(),
            doc.table.rows
        );
        assert_eq!(records("x\r\n\"\"").unwrap(), records("x\n\n").unwrap());
        assert_eq!(records("a,b,").unwrap()[0], ["a", "b", ""]);
    }

    #[test]
    fn malformed_csv_reports_the_source_location_or_record() {
        for (input, hint) in [
            ("a,b\n\"not closed,b", "line 2"),
            ("a\"a,b", "column 2"),
            ("\"a\"b,c", "column 4"),
            ("a,b\nc,d,e", "Record 2"),
        ] {
            assert!(records(input).unwrap_err().contains(hint));
        }
    }

    #[test]
    fn table_limits_never_truncate_exported_csv() {
        let input = "x,y\n".repeat(MAX_ROWS + 1);
        let doc = parse(&input).unwrap();
        assert!(doc.table.limited);
        assert_eq!(records(&doc.outputs[1].text).unwrap().len(), MAX_ROWS + 1);
    }
}
