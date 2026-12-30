use super::{Document, Kind, MAX_ROWS, Output, Table};
use serde_json::Value;

pub fn parse(input: &str) -> Result<Document, String> {
    let value: Value = serde_json::from_str(input).map_err(|e| format!("Invalid JSON: {e}"))?;
    let (formatted, compact, keys) = render(input)?;
    if keys != member_count(&value) {
        return Err("Duplicate object keys would make the preview ambiguous. Give each key in an object a unique name.".into());
    }
    let mut table = Table::new(&["JSON Pointer", "Type", "Value"]);
    visit(&value, "", &mut table);
    let mut outputs = vec![
        Output::new("Format", formatted, "json"),
        Output::new("Compact", compact, "json"),
    ];
    if let Value::String(ref s) = value {
        outputs.push(Output::new("Unescape", s.clone(), "txt"));
    }
    let summary = match value {
        Value::Object(map) => format!("Object · {} top-level keys", map.len()),
        Value::Array(list) => format!("Array · {} elements", list.len()),
        _ => format!("{} value", table.rows[0][1]),
    };
    Ok(Document {
        kind: Kind::Json,
        summary,
        table,
        outputs,
    })
}

fn member_count(value: &Value) -> usize {
    match value {
        Value::Array(array) => array.iter().map(member_count).sum(),
        Value::Object(map) => map.len() + map.values().map(member_count).sum::<usize>(),
        _ => 0,
    }
}

// Format validated tokens, not a reserialized Value: preserve escapes, -0 and numeric lexemes.
fn render(input: &str) -> Result<(String, String, usize), String> {
    let mut pretty = String::new();
    let mut compact = String::new();
    let (mut string, mut escaped) = (false, false);
    let (mut depth, mut keys) = (0_usize, 0);
    let mut previous = None;
    for c in input.chars() {
        if string {
            pretty.push(c);
            compact.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                string = false;
            }
            continue;
        }
        if c.is_ascii_whitespace() {
            continue;
        }
        let after_open = matches!(previous, Some('[' | '{'));
        let closing = matches!(c, ']' | '}');
        if closing {
            depth -= 1;
        }
        if (closing != after_open) || previous == Some(',') {
            pretty.push('\n');
            pretty.extend(std::iter::repeat_n(' ', 2 * depth));
        }
        pretty.push(c);
        compact.push(c);
        match c {
            '"' => string = true,
            '[' | '{' => depth += 1,
            ':' => {
                pretty.push(' ');
                keys += 1;
            }
            _ => {}
        }
        previous = Some(c);
        if pretty.len() > 4 << 20 {
            return Err("Indented JSON exceeds 4 MiB. Try a shallower or smaller document.".into());
        }
    }
    Ok((pretty, compact, keys))
}

fn visit(value: &Value, path: &str, table: &mut Table) {
    // A long shared key can otherwise be replicated in hundreds of child pointers.
    if path.len() > 4096 {
        table.limited = true;
        return;
    }
    let (kind, display) = match value {
        Value::Object(map) => ("Object", format!("{} keys", map.len())),
        Value::Array(list) => ("Array", format!("{} items", list.len())),
        Value::String(text) => ("String", text.clone()),
        Value::Number(n) => ("Number", n.to_string()),
        Value::Bool(b) => ("Boolean", b.to_string()),
        Value::Null => ("Null", "null".into()),
    };
    table.rows.push(vec![
        if path.is_empty() { "(root)" } else { path }.into(),
        kind.into(),
        display,
    ]);
    match value {
        Value::Array(list) => {
            for (i, child) in list.iter().enumerate() {
                if table.rows.len() == MAX_ROWS {
                    table.limited = true;
                    break;
                }
                visit(child, &format!("{path}/{i}"), table);
            }
        }
        Value::Object(map) => {
            for (key, child) in map {
                if table.rows.len() == MAX_ROWS {
                    table.limited = true;
                    break;
                }
                let escaped = key.replace('~', "~0").replace('/', "~1");
                visit(child, &format!("{path}/{escaped}"), table);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pretty_and_compact_preserve_number_tokens_escapes_and_order() {
        let input =
            r#" {"z": [9007199254740993, -0,1.20E-04,{}, [] ], "a/b~":"a \" b : , [ ] \u2603"} "#;
        let doc = parse(input).unwrap();
        let compact = &doc.outputs[1].text;
        assert_eq!(
            compact,
            r#"{"z":[9007199254740993,-0,1.20E-04,{},[]],"a/b~":"a \" b : , [ ] \u2603"}"#
        );
        assert_eq!(
            parse(&doc.outputs[0].text).unwrap().outputs[1].text,
            *compact
        );
        assert!(
            doc.outputs[0]
                .text
                .contains("\n  \"z\": [\n    9007199254740993")
        );
        assert_eq!(doc.table.rows.last().unwrap()[0], "/a~1b~0");
    }

    #[test]
    fn prevents_silent_duplicate_loss_and_unescapes_a_json_string() {
        assert!(
            parse(r#"{"x":{"same":1,"s\u0061me":2}}"#)
                .unwrap_err()
                .contains("Duplicate")
        );
        assert!(parse(r#"{"x":{"same":1},"y":{"same":2}}"#).is_ok());
        let string = parse(r#""one\ntwo\t\"3\"""#).unwrap();
        assert_eq!(string.outputs[2].text, "one\ntwo\t\"3\"");
    }

    #[test]
    fn long_json_pointers_do_not_amplify_the_table_or_truncate_output() {
        let input = format!(r#"{{"{}":[1,2,3],"small":true}}"#, "x".repeat(4096));
        let doc = parse(&input).unwrap();
        assert!(doc.table.limited);
        assert_eq!(doc.table.rows[1][0], "/small");
        assert_eq!(doc.outputs[1].text, input);
    }
}
