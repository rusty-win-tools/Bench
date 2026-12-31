#[path = "local.rs"]
mod local;

use anyhow::{Context, Result, anyhow, bail, ensure};
use rusty_bench_engine::{
    engine::{self, Document, Encoding, Kind, Options, Output, Unit},
    files,
};
use serde_json::{Value, json};
use std::path::Path;

#[derive(Default)]
pub struct Engine {
    revision: u64,
    document: Option<Document>,
}

fn local_path(path: &Value) -> Result<&Path> {
    let path = Path::new(path.as_str().context("Choose a file.")?);
    ensure!(
        crate::store::local(path),
        "Choose a local file, not a share, device or alternate stream."
    );
    Ok(path)
}

fn open(r: &Value) -> Result<Value> {
    let input = if let Some(paths) = r.get("paths") {
        let Some([file]) = paths.as_array().map(Vec::as_slice) else {
            bail!("Choose one UTF-8 text file.");
        };
        ensure!(r.get("path").is_none(), "Choose one UTF-8 text file.");
        file
    } else {
        &r["path"]
    };
    let path = local_path(input)?;
    let _guards = local::guard(path, true)?;
    Ok(json!(files::read(path).map_err(anyhow::Error::msg)?))
}

#[derive(serde::Serialize)]
struct OutputPreview<'a> {
    name: &'a str,
    ext: &'a str,
    bytes: usize,
    preview: &'a str,
    truncated: bool,
    copy: bool,
}

fn describe(out: &Output) -> OutputPreview<'_> {
    let prefix = &out.text[..out.text.floor_char_boundary(32 * 1024)];
    let end = prefix
        .match_indices('\n')
        .nth(499)
        .map_or(prefix.len(), |(i, _)| i);
    OutputPreview {
        name: out.name,
        ext: out.ext,
        bytes: out.text.len(),
        preview: &prefix[..end],
        truncated: end < out.text.len(),
        copy: !out.text.contains('\0'),
    }
}

fn choice<T: Copy>(options: &[T], value: &Value) -> Result<T> {
    let index = if value.is_null() {
        0
    } else {
        value.as_u64().context("Invalid analysis option.")?
    };
    options
        .get(usize::try_from(index)?)
        .copied()
        .context("Unknown analysis option.")
}

impl Engine {
    pub fn handle(&mut self, r: &Value) -> Result<Value> {
        match r["op"].as_str() {
            Some("options") => Ok(json!({
                "units": Unit::ALL.map(Unit::label),
                "encodings": Encoding::ALL.map(Encoding::label)
            })),
            Some("open") => open(r),
            Some("clear") => {
                self.document = None;
                Ok(json!(true))
            }
            Some("analyze") => {
                self.document = None;
                let text = r["text"]
                    .as_str()
                    .context("Type, paste or open some text.")?;
                ensure!(!text.is_empty(), "Type, paste or open some text.");
                let options = Options {
                    kind: choice(&Kind::ALL, &r["kind"])?,
                    unit: choice(&Unit::ALL, &r["unit"])?,
                    encoding: choice(&Encoding::ALL, &r["encoding"])?,
                    form_spaces: r["form"] == true,
                };
                let doc = engine::analyze(text, options)
                    .map_err(|problem| anyhow!("{}: {}", problem.kind.name(), problem.message))?;
                self.revision += 1;
                let info = json!({
                    "revision": self.revision, "kind": doc.kind.name(), "summary": doc.summary,
                    "headers": doc.table.headers, "rows": doc.table.rows, "limited": doc.table.limited,
                    "outputs": doc.outputs.iter().map(describe).collect::<Vec<_>>()
                });
                self.document = Some(doc);
                Ok(info)
            }
            Some(op @ ("copy" | "export")) => {
                ensure!(
                    r["revision"] == self.revision,
                    "Input changed. Review the new preview first."
                );
                let output = self
                    .document
                    .as_ref()
                    .and_then(|doc| doc.outputs.iter().find(|o| o.name == r["name"]))
                    .context("Analyze the current input and choose an output.")?;
                if op == "copy" {
                    ensure!(
                        !output.text.contains('\0'),
                        "The clipboard cannot hold NUL characters. Export a file instead."
                    );
                    Ok(json!(output.text))
                } else {
                    let path = local_path(&r["path"])?;
                    ensure!(
                        path.extension().and_then(|s| s.to_str()) == Some(output.ext),
                        "Choose a .{} filename for {}.",
                        output.ext,
                        output.name
                    );
                    let _guards = local::guard(path, false)?;
                    files::export(path, &output.text).map_err(anyhow::Error::msg)?;
                    Ok(json!(output.text.len()))
                }
            }
            _ => bail!("Unknown Bench operation."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reviewed_open_validates_the_whole_selection_without_replacing_an_analysis() {
        use std::{fs, io::Write};
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join(format!("review-{}.txt", std::process::id()));
        fs::File::create_new(&path)
            .unwrap()
            .write_all(b"\xef\xbb\xbfone\r\ntwo\n")
            .unwrap();
        let mut e = Engine::default();
        let current = e
            .handle(&json!({"op":"analyze","text":"original"}))
            .unwrap();
        for paths in [
            json!([]),
            json!([path, path]),
            json!([path.parent()]),
            json!([r"F:\NUL.txt"]),
            json!([r"\\server\share\input.txt"]),
        ] {
            assert!(e.handle(&json!({"op":"open","paths":paths})).is_err());
        }
        let read = json!({"op":"open","paths":[path]});
        assert_eq!(e.handle(&read).unwrap(), "one\r\ntwo\n");
        fs::write(&path, b"text\0").unwrap();
        assert!(e.handle(&read).is_err());
        fs::write(&path, vec![b'x'; engine::MAX_INPUT + 1]).unwrap();
        assert!(e.handle(&read).is_err());
        fs::remove_file(path).unwrap();
        assert_eq!(
            e.handle(&json!({"op":"copy","name":"Format","revision":current["revision"]}))
                .unwrap(),
            "original"
        );
    }

    #[test]
    fn stale_and_failed_analyses_cannot_copy_the_previous_input() {
        let mut e = Engine::default();
        let first = e
            .handle(&json!({"op":"analyze", "text":"{\"x/y\":1.0500}"}))
            .unwrap();
        assert_eq!(first["rows"][1][0], "/x~1y");
        let copy = json!({"op":"copy", "revision":first["revision"], "name":"Compact"});
        assert_eq!(e.handle(&copy).unwrap(), "{\"x/y\":1.0500}");
        assert!(e.handle(&json!({"op":"analyze", "text":"{"})).is_err());
        assert!(e.handle(&copy).is_err());
        e.handle(&json!({"op":"analyze", "text":"next"})).unwrap();
        assert!(e.handle(&copy).is_err());
    }

    #[test]
    fn limited_csv_table_and_preview_do_not_truncate_a_named_copy() {
        let mut e = Engine::default();
        let text = "x,\"a\nb\"\r\n".repeat(510);
        let doc = e.handle(&json!({"op":"analyze", "text":text})).unwrap();
        assert_eq!(doc["limited"], true);
        assert_eq!(doc["rows"][0][1], "a\nb");
        assert_eq!(doc["outputs"][1]["truncated"], true);
        assert_eq!(
            e.handle(&json!({"op":"copy","name":"Compact","revision":doc["revision"]}))
                .unwrap(),
            text.trim_end()
        );
    }

    #[test]
    fn percent_decoded_nul_is_export_only() {
        let mut e = Engine::default();
        let doc = e.handle(&json!({"op":"analyze","text":"%00"})).unwrap();
        assert_eq!(doc["outputs"][0]["copy"], false);
        assert!(
            e.handle(&json!({"op":"copy","name":"Decode","revision":doc["revision"]}))
                .is_err()
        );
    }
}
