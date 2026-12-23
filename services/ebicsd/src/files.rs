//! Where a file kontod refused is kept.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// A name part from configuration: letters, digits, `.` and `-` only.
fn safe(label: &str) -> String {
    label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(unix)]
fn private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

fn private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Keep `bytes` and why in `dir` (mode 0700) as `<stamp>-<label>-<n>.xml` and `.json`
/// (mode 0600), and sync them, before the download is acknowledged.
///
/// # Errors
///
/// The file system's error; the download is then not acknowledged.
pub fn quarantine(
    dir: &Path,
    (stamp, label, n): (&str, &str, usize),
    bytes: &[u8],
    why: &Value,
) -> std::io::Result<PathBuf> {
    private_dir(dir)?;
    let base = format!("{stamp}-{}-{n}", safe(label));
    let file = dir.join(format!("{base}.xml"));
    private_file(&file, bytes)?;
    private_file(
        &dir.join(format!("{base}.json")),
        format!("{why:#}\n").as_bytes(),
    )?;
    std::fs::File::open(dir)?.sync_all()?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_refused_file_is_kept_for_its_owner_only() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("quarantine");
        let why = serde_json::json!({ "type": "urn:konto:refusal:statement_foreign" });
        let file = quarantine(
            &dir,
            ("20270301T090000Z", "camt.053/../x", 0),
            b"<Document/>",
            &why,
        )
        .unwrap();
        assert_eq!(
            file.file_name().unwrap(),
            "20270301T090000Z-camt.053_.._x-0.xml"
        );
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&dir), mode(&file)), (0o700, 0o600));
        assert_eq!(std::fs::read(&file).unwrap(), b"<Document/>");
        assert!(
            std::fs::read_to_string(dir.join("20270301T090000Z-camt.053_.._x-0.json"))
                .unwrap()
                .contains("statement_foreign")
        );
        assert!(
            quarantine(
                &dir,
                ("20270301T090000Z", "camt.053/../x", 0),
                b"again",
                &why
            )
            .is_err()
        );
    }
}
