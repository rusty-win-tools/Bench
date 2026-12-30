use super::{Document, Kind, Output, Table};
use ::url::Url;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde_json::{Map, Value};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encoding {
    #[default]
    Auto,
    Encoded,
    Literal,
}

impl Encoding {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Encoded, Self::Literal];
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Guess encoding",
            Self::Encoded => "Encoded input",
            Self::Literal => "Literal input",
        }
    }
}

fn is_query(s: &str) -> bool {
    s.starts_with('?')
        || s.split_once('=').is_some_and(|(key, _)| {
            !key.is_empty()
                && !key.contains([':', '/', ',', '&', '#', '"', '?'])
                && !key.contains(char::is_whitespace)
        })
}

pub fn looks_like_url(s: &str) -> bool {
    if s.contains(['\r', '\n']) {
        return false;
    }
    is_query(s)
        || s.split_once(':').is_some_and(|(scheme, rest)| {
            scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
                && (rest.starts_with("//")
                    || matches!(
                        scheme.to_ascii_lowercase().as_str(),
                        "https" | "http" | "mailto" | "file" | "urn" | "ftp"
                    ))
        })
}

pub fn looks_percent_encoded(s: &str) -> bool {
    s.as_bytes()
        .windows(2)
        .any(|pair| pair[0] == b'%' && !pair[1].is_ascii_whitespace())
}

const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

pub fn encode(s: &str, form_spaces: bool) -> String {
    let encoded = utf8_percent_encode(s, COMPONENT).to_string();
    if form_spaces {
        encoded.replace("%20", "+")
    } else {
        encoded
    }
}

fn validate(s: &str) -> Result<(), String> {
    let bytes = s.as_bytes();
    for (i, byte) in bytes.iter().enumerate() {
        if *byte == b'%'
            && !(bytes.get(i + 1).is_some_and(u8::is_ascii_hexdigit)
                && bytes.get(i + 2).is_some_and(u8::is_ascii_hexdigit))
        {
            return Err(format!(
                "Invalid percent escape at byte {}. Expected % followed by two hex digits.",
                i + 1
            ));
        }
    }
    Ok(())
}

fn decode(s: &str, form_spaces: bool) -> Result<String, String> {
    validate(s)?;
    let text = if form_spaces && s.contains('+') {
        Cow::Owned(s.replace('+', " "))
    } else {
        Cow::Borrowed(s)
    };
    percent_decode_str(&text)
        .decode_utf8()
        .map(|v| v.into_owned())
        .map_err(|e| {
            format!(
                "Percent escapes do not form valid UTF-8 at decoded byte {}.",
                e.valid_up_to() + 1
            )
        })
}

pub fn component(input: &str, encoding: Encoding, form_spaces: bool) -> Result<Document, String> {
    let encoded_input = match encoding {
        Encoding::Auto => input.contains('%') || (form_spaces && input.contains('+')),
        Encoding::Encoded => true,
        Encoding::Literal => false,
    };
    let plain = if encoded_input {
        decode(input, form_spaces)
            .map_err(|e| format!("{e} Choose Literal input to encode a percent sign."))?
    } else {
        input.to_string()
    };
    let encoded = encode(&plain, form_spaces);
    let mut table = Table::new(&["Component", "Value"]);
    table.pair("Decoded", &plain);
    table.pair("Encoded", &encoded);
    table.pair("UTF-8 bytes", plain.len().to_string());
    table.pair("Plus sign", if form_spaces { "Space" } else { "Literal +" });
    let mut outputs = vec![
        Output::new("Decode", plain, "txt"),
        Output::new("Encode", encoded, "txt"),
    ];
    if !encoded_input {
        outputs.swap(0, 1);
    }
    Ok(Document {
        kind: Kind::Percent,
        summary: if encoded_input {
            "Encoded → UTF-8"
        } else {
            "Literal → URL component"
        }
        .into(),
        table,
        outputs,
    })
}

fn query_pairs(query: &str) -> Result<Vec<[String; 2]>, String> {
    let mut pairs = Vec::new();
    for pair in query.split('&').filter(|part| !part.is_empty()) {
        if pairs.len() == 8192 {
            return Err("Query is limited to 8,192 pairs.".into());
        }
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        pairs.push([decode(name, true)?, decode(value, true)?]);
    }
    Ok(pairs)
}

pub fn parse(input: &str) -> Result<Document, String> {
    if input.chars().any(char::is_control) {
        return Err("Use one URL or query; percent-encode control characters.".into());
    }
    validate(input)?;
    let mut table = Table::new(&["Component", "Value"]);
    let mut fields = Map::new();
    let mut add = |name: &str, value: &str| {
        table.pair(name, value);
        fields.insert(name.into(), Value::String(value.into()));
    };
    let normalized;
    let pairs;
    let category;
    if is_query(input) {
        category = "Query";
        let body = input.strip_prefix('?').unwrap_or(input);
        let (query, fragment) = body
            .split_once('#')
            .map_or((body, None), |(q, f)| (q, Some(f)));
        pairs = query_pairs(query)?;
        let mut canonical = pairs
            .iter()
            .map(|[key, value]| format!("{}={}", encode(key, true), encode(value, true)))
            .collect::<Vec<_>>()
            .join("&");
        if input.starts_with('?') {
            canonical.insert(0, '?');
        }
        if let Some(fragment) = fragment {
            let fragment = decode(fragment, false)?;
            add("fragment", &fragment);
            canonical.push('#');
            canonical.push_str(&encode(&fragment, false));
        }
        normalized = canonical;
    } else {
        category = "URL";
        let url = Url::parse(input).map_err(|e| {
            format!(
                "Cannot parse URL ({e}). Include a scheme, or enter a query such as ?key=value."
            )
        })?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err("Remove embedded usernames and passwords before inspecting a URL.".into());
        }
        add("scheme", url.scheme());
        if let Some(host) = url.host_str() {
            add("host", host);
        }
        if let Some(port) = url.port_or_known_default() {
            add("effectivePort", &port.to_string());
        }
        add("path", url.path());
        add("decodedPath", &decode(url.path(), false)?);
        if let Some(fragment) = url.fragment() {
            add("fragment", &decode(fragment, false)?);
        }
        pairs = query_pairs(url.query().unwrap_or_default())?;
        normalized = url.to_string();
    }
    table.pair("normalized", &normalized);
    for (i, [key, value]) in pairs.iter().enumerate() {
        table.pair(format!("query[{}] key", i + 1), key);
        table.pair(format!("query[{}] value", i + 1), value);
    }
    let count = pairs.len();
    fields.insert(
        "queryPairs".into(),
        serde_json::to_value(pairs).map_err(|e| e.to_string())?,
    );
    let formatted = serde_json::to_string_pretty(&fields).map_err(|e| e.to_string())?;
    Ok(Document {
        kind: Kind::Url,
        summary: format!("{category} · {count} query pairs"),
        table,
        outputs: vec![
            Output::new("Format", formatted, "json"),
            Output::new("Compact", normalized, "txt"),
            Output::new("Encode", encode(input, false), "txt"),
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn split_before_decoding_preserves_repeated_query_keys_separators_and_pluses() {
        let doc =
            parse("https://EXAMPLE.test:8443/a+b%2Fc?tag=one+two&tag=a%26b%3Dc&x=%2B&empty=#x%20y")
                .unwrap();
        let parts: Value = serde_json::from_str(&doc.outputs[0].text).unwrap();
        assert_eq!(parts["host"], "example.test");
        assert_eq!(parts["effectivePort"], "8443");
        assert_eq!(parts["decodedPath"], "/a+b/c");
        assert_eq!(parts["fragment"], "x y");
        assert_eq!(
            parts["queryPairs"],
            json!([
                ["tag", "one two"],
                ["tag", "a&b=c"],
                ["x", "+"],
                ["empty", ""]
            ])
        );
        assert_eq!(
            parse("?city=New%20York&flag").unwrap().outputs[1].text,
            "?city=New+York&flag="
        );
    }

    #[test]
    fn component_encoding_is_utf8_strict_and_escapes_exactly_once() {
        let original = "雪 +/% ~";
        let escaped = encode(original, false);
        assert_eq!(escaped, "%E9%9B%AA%20%2B%2F%25%20~");
        assert_eq!(decode(&escaped, false).unwrap(), original);
        assert_eq!(decode("A+B%2B", true).unwrap(), "A B+");
        assert_eq!(decode("A+B%2B", false).unwrap(), "A+B+");
        assert_eq!(
            component("%252F", Encoding::Encoded, false)
                .unwrap()
                .outputs[0]
                .text,
            "%2F"
        );
        assert_eq!(
            component("50%", Encoding::Literal, false).unwrap().outputs[0].text,
            "50%25"
        );
        for bad in ["%", "x%2", "x%Q0", "%FF"] {
            assert!(decode(bad, false).is_err());
        }
    }

    #[test]
    fn malformed_and_credential_bearing_urls_do_not_produce_outputs() {
        for bad in [
            "https://",
            "http://example.test/%xz",
            "?bad=%ff",
            "https://name@example.test/",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
