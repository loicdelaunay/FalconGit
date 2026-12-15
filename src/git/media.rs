//! Old and new content of a file for visual comparison (images, videos), Git LFS included.

use super::diff::DiffSource;
use anyhow::Result;
use git2::{Oid, Repository};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Video,
}

const IMAGE_EXT: [&str; 14] = ["png", "jpg", "jpeg", "gif", "bmp", "webp", "ico", "tif", "tiff", "tga", "qoi", "pbm", "pgm", "ppm"];
const VIDEO_EXT: [&str; 14] = ["mp4", "m4v", "mov", "webm", "mkv", "avi", "wmv", "flv", "mpg", "mpeg", "3gp", "ogv", "ts", "mts"];

/// Kind of media from the file extension.
pub fn media_kind(path: &str) -> Option<MediaKind> {
    let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
    if IMAGE_EXT.contains(&ext.as_str()) {
        Some(MediaKind::Image)
    } else if VIDEO_EXT.contains(&ext.as_str()) {
        Some(MediaKind::Video)
    } else {
        None
    }
}

/// One side (old or new) of a media file.
#[derive(Clone, Debug, Default)]
pub struct MediaFile {
    /// the file exists on this side
    pub exists: bool,
    /// content, when read (images, or a video that is not on disk)
    pub bytes: Option<Arc<Vec<u8>>>,
    /// a file on disk with this content (working copy or LFS object), for external tools
    pub disk_path: Option<PathBuf>,
    pub size: u64,
    /// identity of the content (blob id or LFS oid), for temporary files
    pub id: String,
    /// stored with Git LFS
    pub lfs: bool,
    /// stored with Git LFS but the object is not downloaded (`git lfs fetch`)
    pub lfs_missing: bool,
}

enum Where<'a> {
    Tree(Option<git2::Tree<'a>>),
    Index,
    Workdir,
}

fn tree_of(repo: &Repository, oid: Oid) -> Option<git2::Tree<'_>> {
    repo.find_commit(oid).ok()?.tree().ok()
}

fn parent_tree_of(repo: &Repository, oid: Oid) -> Option<git2::Tree<'_>> {
    repo.find_commit(oid).ok()?.parent(0).ok()?.tree().ok()
}

/// Content of `path` at the old and the new side of a diff. With `read_disk` false, files
/// on disk (working copy, LFS objects) are not read, only pointed to (videos).
pub fn media_sides(repo: &Repository, src: &DiffSource, path: &str, old_path: Option<&str>, read_disk: bool) -> Result<(MediaFile, MediaFile)> {
    let head = || repo.head().ok().and_then(|h| h.peel_to_tree().ok());
    let (old, new) = match src {
        DiffSource::Unstaged => (Where::Index, Where::Workdir),
        DiffSource::Staged => (Where::Tree(head()), Where::Index),
        DiffSource::Commit(c) => (Where::Tree(parent_tree_of(repo, *c)), Where::Tree(tree_of(repo, *c))),
        DiffSource::Range(a, b) => (Where::Tree(tree_of(repo, *a)), Where::Tree(tree_of(repo, *b))),
    };
    let old_file = side(repo, &old, old_path.unwrap_or(path), read_disk)?;
    let new_file = side(repo, &new, path, read_disk)?;
    Ok((old_file, new_file))
}

fn side(repo: &Repository, at: &Where, path: &str, read_disk: bool) -> Result<MediaFile> {
    let blob_id = match at {
        Where::Tree(None) => return Ok(MediaFile::default()),
        Where::Tree(Some(t)) => match t.get_path(std::path::Path::new(path)) {
            Ok(e) => e.id(),
            Err(_) => return Ok(MediaFile::default()),
        },
        Where::Index => match repo.index()?.get_path(std::path::Path::new(path), 0) {
            Some(e) => e.id,
            None => return Ok(MediaFile::default()),
        },
        Where::Workdir => {
            let Some(wd) = repo.workdir() else { return Ok(MediaFile::default()) };
            let p = wd.join(path);
            let Ok(meta) = std::fs::metadata(&p) else { return Ok(MediaFile::default()) };
            let mut f = MediaFile { exists: true, size: meta.len(), disk_path: Some(p.clone()), ..Default::default() };
            if read_disk || meta.len() < 1024 {
                let bytes = std::fs::read(&p)?;
                // a working copy can still be a pointer (LFS not installed, or not checked out)
                if let Some(lfs) = resolve_lfs(repo, &bytes, read_disk)? {
                    return Ok(lfs);
                }
                f.id = Oid::hash_object(git2::ObjectType::Blob, &bytes).map(|o| o.to_string()).unwrap_or_default();
                f.bytes = Some(Arc::new(bytes));
            } else {
                f.id = format!("wd-{}-{}", meta.len(), meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis()).unwrap_or(0));
            }
            return Ok(f);
        }
    };
    let blob = repo.find_blob(blob_id)?;
    let content = blob.content();
    if let Some(lfs) = resolve_lfs(repo, content, read_disk)? {
        return Ok(lfs);
    }
    Ok(MediaFile { exists: true, size: content.len() as u64, bytes: Some(Arc::new(content.to_vec())), id: blob_id.to_string(), ..Default::default() })
}

/// Parses a Git LFS pointer: (sha256 oid, size).
pub fn parse_lfs_pointer(bytes: &[u8]) -> Option<(String, u64)> {
    if bytes.len() > 1024 || !bytes.starts_with(b"version https://git-lfs.github.com/spec/") {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let mut oid = None;
    let mut size = 0;
    for line in text.lines() {
        if let Some(o) = line.strip_prefix("oid sha256:") {
            oid = Some(o.trim().to_string());
        } else if let Some(s) = line.strip_prefix("size ") {
            size = s.trim().parse().unwrap_or(0);
        }
    }
    let oid = oid.filter(|o| o.len() == 64 && o.bytes().all(|c| c.is_ascii_hexdigit()))?;
    Some((oid, size))
}

/// Content behind an LFS pointer, from the local LFS store.
fn resolve_lfs(repo: &Repository, bytes: &[u8], read_disk: bool) -> Result<Option<MediaFile>> {
    let Some((oid, size)) = parse_lfs_pointer(bytes) else { return Ok(None) };
    let store = repo.commondir().join("lfs").join("objects").join(&oid[0..2]).join(&oid[2..4]).join(&oid);
    let mut f = MediaFile { exists: true, size, id: oid, lfs: true, ..Default::default() };
    if store.is_file() {
        if read_disk {
            f.bytes = Some(Arc::new(std::fs::read(&store)?));
        }
        f.disk_path = Some(store);
    } else {
        f.lfs_missing = true;
    }
    Ok(Some(f))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_and_pointers() {
        assert_eq!(media_kind("a/b/Logo.PNG"), Some(MediaKind::Image));
        assert_eq!(media_kind("clip.mov"), Some(MediaKind::Video));
        assert_eq!(media_kind("README.md"), None);
        assert_eq!(media_kind("Makefile"), None);
        let p = b"version https://git-lfs.github.com/spec/v1\noid sha256:4d7a214614ab2935c943f9e0ff69d22eadbb8f32b1258daaa5e2ca24d17e2393\nsize 12345\n";
        let (oid, size) = parse_lfs_pointer(p).unwrap();
        assert_eq!(size, 12345);
        assert!(oid.starts_with("4d7a21"));
        assert!(parse_lfs_pointer(b"\x89PNG....").is_none());
    }

    /// Committed LFS pointers are read from the local LFS store; a missing object is reported.
    #[test]
    fn lfs_and_working_copy_sides() {
        let dir = std::env::temp_dir().join(format!("fg-media-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let repo = Repository::init(&dir).unwrap();
        let mut cfg = repo.config().unwrap();
        cfg.set_str("user.name", "t").unwrap();
        cfg.set_str("user.email", "t@t").unwrap();
        let content = b"real picture bytes";
        let oid = "aa11bb22cc33dd44ee55ff6677889900aabbccddeeff00112233445566778899";
        let pointer = format!("version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {}\n", content.len());
        std::fs::write(dir.join("pic.png"), &pointer).unwrap();
        super::super::status::stage_all(&repo).unwrap();
        super::super::ops::commit(&repo, "pointer", false, None, None).unwrap();
        let head = repo.head().unwrap().peel_to_commit().unwrap().id();
        let (old, new) = media_sides(&repo, &DiffSource::Commit(head), "pic.png", None, true).unwrap();
        assert!(!old.exists);
        assert!(new.lfs && new.lfs_missing && new.bytes.is_none());
        // the object is downloaded: its content is used
        let store = dir.join(".git/lfs/objects/aa/11");
        std::fs::create_dir_all(&store).unwrap();
        std::fs::write(store.join(oid), content).unwrap();
        let (_, new) = media_sides(&repo, &DiffSource::Commit(head), "pic.png", None, true).unwrap();
        assert!(new.lfs && !new.lfs_missing);
        assert_eq!(new.bytes.as_deref().map(|b| b.as_slice()), Some(&content[..]));
        assert_eq!(new.size, content.len() as u64);
        // working copy against the index
        std::fs::write(dir.join("pic.png"), b"edited").unwrap();
        let (old, new) = media_sides(&repo, &DiffSource::Unstaged, "pic.png", None, true).unwrap();
        assert_eq!(old.bytes.as_deref().map(|b| b.as_slice()), Some(&content[..]));
        assert_eq!(new.bytes.as_deref().map(|b| b.as_slice()), Some(&b"edited"[..]));
        assert!(new.disk_path.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
