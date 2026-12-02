//! File names that never overwrite (`download-path.js`, moved here by ADR-016): `Title.mp4`, then
//! `Title 2.mp4`, also counting names already handed out in this download.
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

/// `path.extname`: from the last dot of the file name, empty for none or a leading dot only.
pub fn extname(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    match name.rfind('.') {
        Some(i) if i > 0 => name[i..].to_string(),
        _ => String::new(),
    }
}

/// `key(file)`: absolute and, on Windows, lowercase, since names there ignore case.
fn key(file: &Path) -> String {
    let full = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
    let text = full.to_string_lossy().into_owned();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reserved {
    /// Where the downloaded file goes, with its own extension.
    pub path: PathBuf,
    /// Where it goes after conversion, with `final_extension`.
    pub final_path: PathBuf,
    pub version: u32,
}

/// `reserveVersionedPath`: the first `title[ n]` free on disk and not in `reserved`, for both the
/// downloaded and the converted extension; both names are added to `reserved`.
pub fn reserve_versioned_path(
    folder: &Path,
    downloaded_path: &Path,
    final_extension: &str,
    reserved: &mut HashSet<String>,
) -> Reserved {
    let source_extension = extname(downloaded_path);
    let name = downloaded_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let title = name
        .strip_suffix(source_extension.as_str())
        .unwrap_or(&name)
        .to_string();
    for version in 1.. {
        let suffix = if version == 1 {
            String::new()
        } else {
            format!(" {version}")
        };
        let path = folder.join(format!("{title}{suffix}{source_extension}"));
        let final_path = folder.join(format!("{title}{suffix}{final_extension}"));
        let keys = [key(&path), key(&final_path)];
        if keys.iter().any(|k| reserved.contains(k)) || path.exists() || final_path.exists() {
            continue;
        }
        reserved.extend(keys);
        return Reserved {
            path,
            final_path,
            version,
        };
    }
    unreachable!("INFALLIBLE: the loop over 1.. only ends by returning")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases of `test-download-path.js`.
    #[test]
    fn versions_like_test_download_path_js() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let temp = |name: &str| folder.join(".frameport-temp").join(name);
        let mut reserved = HashSet::new();
        let first = reserve_versioned_path(folder, &temp("Clip.webm"), ".mp4", &mut reserved);
        assert_eq!(
            (first.version, first.path.clone()),
            (1, folder.join("Clip.webm"))
        );
        let second = reserve_versioned_path(folder, &temp("Clip.webm"), ".mp4", &mut reserved);
        assert_eq!(
            (second.version, second.path),
            (2, folder.join("Clip 2.webm")),
            "same title becomes another version"
        );
        std::fs::write(folder.join("Movie.mp4"), "existing converted file").unwrap();
        let movie =
            reserve_versioned_path(folder, &temp("Movie.webm"), ".mp4", &mut HashSet::new());
        assert_eq!(
            (movie.version, movie.path),
            (2, folder.join("Movie 2.webm")),
            "reserve the converted extension too"
        );
        assert_eq!(first.final_path, folder.join("Clip.mp4"));
    }

    #[test]
    fn extname_like_node() {
        let e = |s: &str| extname(Path::new(s));
        assert_eq!(
            (e("a.webm"), e("a.b.mp4"), e(".hidden"), e("noext"), e("a.")),
            (
                ".webm".into(),
                ".mp4".into(),
                String::new(),
                String::new(),
                ".".into()
            )
        );
    }

    #[test]
    fn case_insensitive_on_windows() {
        let dir = tempfile::tempdir().unwrap();
        let mut reserved = HashSet::new();
        reserve_versioned_path(dir.path(), Path::new("x/Clip.webm"), ".mp4", &mut reserved);
        let again =
            reserve_versioned_path(dir.path(), Path::new("x/CLIP.webm"), ".mp4", &mut reserved);
        assert_eq!(again.version, if cfg!(windows) { 2 } else { 1 });
    }
}
