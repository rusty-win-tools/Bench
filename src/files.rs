use crate::engine::MAX_INPUT;
use std::{
    fs::File,
    io::{ErrorKind, Read, Write},
    path::Path,
};

pub fn read(path: &Path) -> Result<String, String> {
    let file = File::open(path).map_err(|e| format!("Cannot open file: {e}"))?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err("Drop one UTF-8 text file, not a folder.".into());
    }
    read_text(file)
}

fn read_text(source: impl Read) -> Result<String, String> {
    let mut bytes = Vec::new();
    source
        .take(MAX_INPUT as u64 + 4)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Cannot read file: {e}"))?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    if bytes.len() > MAX_INPUT {
        return Err("Choose a text file up to 256 KiB.".into());
    }
    if bytes.contains(&0) {
        return Err("File contains NUL bytes. Choose UTF-8 text, not binary or UTF-16.".into());
    }
    std::str::from_utf8(bytes).map(str::to_owned).map_err(|e| {
        format!(
            "Not UTF-8 at byte {}. Convert the file to UTF-8 first.",
            e.valid_up_to() + 1
        )
    })
}

pub fn export(path: &Path, text: &str) -> Result<(), String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "csv" | "txt" | "json") {
        return Err("Choose a .txt, .csv or .json file.".into());
    }
    let mut file = File::create_new(path).map_err(|e| {
        if e.kind() == ErrorKind::AlreadyExists {
            "File already exists. Choose a new name; Bench does not overwrite.".to_owned()
        } else {
            format!("Cannot create the export: {e}")
        }
    })?;
    file.write_all(text.as_bytes())
        .and_then(|_| file.sync_all())
        .map_err(|e| format!("Could not finish writing. The new file may be incomplete: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_bom_is_removed_without_touching_csv_line_breaks() {
        assert_eq!(
            read_text(&b"\xef\xbb\xbfone,two\r\n"[..]).unwrap(),
            "one,two\r\n"
        );
        assert!(read_text(&b"bad\xff"[..]).is_err());
        assert!(read_text(&b"\0binary"[..]).is_err());
        assert!(read_text(vec![b' '; MAX_INPUT + 1].as_slice()).is_err());
    }

    #[test]
    fn export_round_trips_utf8_but_never_overwrites_the_first_result() {
        let filename = format!("bench-test-{}.txt", std::process::id());
        let path = Path::new(&filename);
        export(path, "one,λ\r\ntwo,雪").unwrap();
        let second = export(path, "replacement");
        let first = read(path);
        std::fs::remove_file(path).unwrap();
        assert!(second.is_err());
        assert_eq!(first.unwrap(), "one,λ\r\ntwo,雪");
    }
}
