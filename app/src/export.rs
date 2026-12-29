//! Profile export (F5): a web view has no dependable way to save a file the page
//! made, so the shell writes it into the Downloads folder.

use micmic::app::{AppError, Export};
use std::io::Write;
use std::path::Path;

/// Write `export` into `dir` without replacing anything; returns the name used.
pub fn save(dir: &Path, export: &Export) -> Result<String, AppError> {
    let failed = |e: std::io::Error| AppError::new("F1", e.to_string());
    std::fs::create_dir_all(dir).map_err(failed)?;
    // A file name only, whatever the library sent.
    let name = Path::new(&export.filename)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("profile.json");
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, "json"));
    let mut n = 1;
    loop {
        let name = match n {
            1 => format!("{stem}.{ext}"),
            _ => format!("{stem} ({n}).{ext}"),
        };
        match std::fs::File::create_new(dir.join(&name)) {
            Ok(mut f) => {
                f.write_all(export.json.as_bytes()).map_err(failed)?;
                return Ok(name);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
            Err(e) => return Err(failed(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_export_never_replaces_a_file_or_leaves_the_folder() {
        let dir = std::env::temp_dir().join(format!("micmic-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let e = Export {
            filename: "../voice.json".into(),
            json: "{}".into(),
        };
        assert_eq!(save(&dir, &e).unwrap(), "voice.json");
        assert_eq!(save(&dir, &e).unwrap(), "voice (2).json");
        assert_eq!(std::fs::read_to_string(dir.join("voice.json")).unwrap(), "{}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
