mod csv;
mod json;
mod timestamp;
mod url;

pub use timestamp::Unit;
pub use url::Encoding;

pub const MAX_INPUT: usize = 256 * 1024;
const MAX_ROWS: usize = 500;
const MAX_COLUMNS: usize = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Auto,
    Json,
    Csv,
    Url,
    Percent,
    Timestamp,
    Text,
}

impl Kind {
    pub const ALL: [Self; 7] = [
        Self::Auto,
        Self::Json,
        Self::Csv,
        Self::Url,
        Self::Percent,
        Self::Timestamp,
        Self::Text,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Auto => "Auto-detect",
            Self::Json => "JSON",
            Self::Csv => "CSV",
            Self::Url => "URL & query",
            Self::Percent => "Percent coding",
            Self::Timestamp => "Timestamp",
            Self::Text => "Plain text",
        }
    }

    fn detect(s: &str) -> Self {
        if s.starts_with(['[', '{'])
            || (s.starts_with('"') && serde_json::from_str::<String>(s).is_ok())
        {
            return Self::Json;
        }
        if url::looks_like_url(s) {
            return Self::Url;
        }
        if csv::looks_like_csv(s) {
            return Self::Csv;
        }
        if timestamp::looks_like_time(s) {
            return Self::Timestamp;
        }
        if s.starts_with('"')
            || matches!(s, "true" | "false" | "null")
            || (matches!(s.as_bytes().first(), Some(b'-' | b'0'..=b'9'))
                && serde_json::from_str::<serde_json::Number>(s).is_ok())
        {
            return Self::Json;
        }
        if url::looks_percent_encoded(s) {
            return Self::Percent;
        }
        Self::Text
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub kind: Kind,
    pub unit: Unit,
    pub encoding: Encoding,
    pub form_spaces: bool,
}

#[derive(Debug)]
pub struct Output {
    pub name: &'static str,
    pub text: String,
    pub ext: &'static str,
}

impl Output {
    fn new(name: &'static str, text: String, ext: &'static str) -> Self {
        Self { name, text, ext }
    }
}

#[derive(Debug)]
pub struct Table {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub limited: bool,
}

impl Table {
    fn new(headers: &[&str]) -> Self {
        Self {
            headers: headers.iter().map(|s| s.to_string()).collect(),
            rows: Vec::new(),
            limited: false,
        }
    }

    fn pair(&mut self, key: impl Into<String>, value: impl Into<String>) {
        if self.rows.len() < MAX_ROWS {
            self.rows.push(vec![key.into(), value.into()]);
        } else {
            self.limited = true;
        }
    }
}

#[derive(Debug)]
pub struct Document {
    pub kind: Kind,
    pub summary: String,
    pub table: Table,
    pub outputs: Vec<Output>,
}

#[derive(Debug)]
pub struct Problem {
    pub kind: Kind,
    pub message: String,
}

pub fn analyze(input: &str, options: Options) -> Result<Document, Problem> {
    if input.len() > MAX_INPUT {
        return Err(Problem {
            kind: options.kind,
            message: "Input exceeds the 256 KiB limit.".into(),
        });
    }
    let trimmed = input.trim();
    let kind = if options.kind == Kind::Auto {
        Kind::detect(trimmed)
    } else {
        options.kind
    };
    let parsed = match kind {
        Kind::Json => json::parse(input),
        Kind::Csv => csv::parse(input),
        Kind::Url => url::parse(trimmed),
        Kind::Percent => url::component(input, options.encoding, options.form_spaces),
        Kind::Timestamp => timestamp::parse(trimmed, options.unit),
        Kind::Text => Ok(text(input)),
        Kind::Auto => unreachable!(),
    };
    let mut document = parsed.map_err(|message| Problem { kind, message })?;
    document
        .outputs
        .push(Output::new("Escape", quoted(input), "json"));
    Ok(document)
}

fn quoted(input: &str) -> String {
    serde_json::to_string(input).expect("a Rust string always serializes to JSON")
}

fn text(input: &str) -> Document {
    let lf = input.replace("\r\n", "\n").replace('\r', "\n");
    let lines = lf.lines().count();
    let chars = input.chars().count();
    let mut table = Table::new(&["Property", "Value"]);
    table.pair("UTF-8 bytes", input.len().to_string());
    table.pair("Unicode scalars", chars.to_string());
    table.pair("Lines", lines.to_string());
    table.pair("Words", input.split_whitespace().count().to_string());
    table.pair("CRLF pairs", input.matches("\r\n").count().to_string());
    Document {
        kind: Kind::Text,
        summary: format!("{lines} lines · {chars} characters"),
        table,
        outputs: vec![
            Output::new("Format", lf, "txt"),
            Output::new(
                "Compact",
                input.split_whitespace().collect::<Vec<_>>().join(" "),
                "txt",
            ),
            Output::new("Encode", url::encode(input, false), "txt"),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_detection_resolves_overlaps_and_allows_forced_interpretation() {
        for (input, kind) in [
            (r#"{"link":"https://example.test/?a=1,b=2"}"#, Kind::Json),
            (r#""single, string""#, Kind::Json),
            (r#""two, fields","data""#, Kind::Csv),
            ("title,value\nx,\"a\nb\"", Kind::Csv),
            ("https://example.test/a,b?q=one%20two", Kind::Url),
            ("a=1&a=2", Kind::Url),
            ("one%2Ftwo", Kind::Percent),
            ("1700000000", Kind::Timestamp),
            ("1700000000000", Kind::Timestamp),
            ("2025-09-07T12:10:00+03:00", Kind::Timestamp),
            ("42", Kind::Json),
            ("0.25", Kind::Json),
            ("50% off", Kind::Text),
        ] {
            assert_eq!(
                analyze(input, Options::default()).unwrap().kind,
                kind,
                "{input}"
            );
        }
        let json = Options {
            kind: Kind::Json,
            ..Default::default()
        };
        assert_eq!(analyze("1700000000", json).unwrap().kind, Kind::Json);
        let text = Options {
            kind: Kind::Text,
            ..Default::default()
        };
        let input = " \t{\"x\":42}\r\n ";
        let doc = analyze(input, text).unwrap();
        assert_eq!(doc.outputs[1].text, "{\"x\":42}");
        assert_eq!(
            serde_json::from_str::<String>(&doc.outputs.last().unwrap().text).unwrap(),
            input
        );
    }

    #[test]
    fn invalid_structured_input_cannot_silently_become_plain_text() {
        let err = analyze("{\n  \"name\":\n}", Options::default()).unwrap_err();
        assert_eq!(err.kind, Kind::Json);
        assert!(err.message.contains("line 3"));
        assert!(analyze("csv,cells\n1", Options::default()).is_err());
        assert!(analyze(&"x".repeat(MAX_INPUT + 1), Options::default()).is_err());
    }
}
