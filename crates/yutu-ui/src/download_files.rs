//! Where downloads sit on disk, and moving them. Plain file work, no app
//! state: the folder is the user's to look at (and may hold their own
//! files), so only paths the database knows are ever renamed or removed.
//!
//! Layout inside the downloads folder: `Favorites/`, one folder per
//! playlist and album, `Songs/` for songs saved by themselves and
//! `Videos/`. A song listed by several is one file under every folder
//! (hard links); where the disk has none, it sits in the first only.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use yutu_core::{OfflineCollection, OfflineKind};

pub(crate) const SONGS_DIR: &str = "Songs";
pub(crate) const VIDEOS_DIR: &str = "Videos";
pub(crate) const FAVORITES_DIR: &str = "Favorites";
/// Files on their way in; anything left here is unfinished.
pub(crate) const INCOMING: &str = ".incoming";
/// Folder names no playlist gets (`art` holds covers in the default
/// folder, `audio` is where early downloads were).
const RESERVED: [&str; 5] = ["songs", "videos", "favorites", "art", "audio"];
/// Longest name in bytes, leaving room for the id and extension.
const NAME_MAX: usize = 180;

/// `text` as a file or folder name that works on every system.
pub(crate) fn label(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        let c = if c.is_control() || "/\\:*?\"<>|".contains(c) {
            '_'
        } else {
            c
        };
        if out.len() + c.len_utf8() > NAME_MAX {
            break;
        }
        out.push(c);
    }
    // Windows drops trailing dots; a leading one hides the file.
    let out = out
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['.', ' '])
        .trim_start();
    if out.is_empty() {
        return "Untitled".into();
    }
    let base = out.split('.').next().unwrap_or(out).to_ascii_uppercase();
    let device = matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && base.ends_with(|c: char| c.is_ascii_digit()));
    if device {
        format!("_{out}")
    } else {
        out.to_string()
    }
}

/// Folder of every collection, in order; equal titles get a number.
pub(crate) fn folder_names(collections: &[OfflineCollection]) -> Vec<String> {
    let mut taken: HashSet<String> = RESERVED.iter().map(|s| s.to_string()).collect();
    collections
        .iter()
        .map(|c| {
            if c.id == crate::AppState::FAVORITES_ID {
                return FAVORITES_DIR.to_string();
            }
            let name = match c.kind {
                OfflineKind::Album if !c.subtitle.is_empty() => {
                    label(&format!("{} - {}", c.subtitle, c.title))
                }
                _ => label(&c.title),
            };
            let mut pick = name.clone();
            let mut n = 2;
            // Folders that differ only in case are one on macOS and
            // Windows.
            while !taken.insert(pick.to_lowercase()) {
                pick = format!("{name} ({n})");
                n += 1;
            }
            pick
        })
        .collect()
}

/// One place a file belongs: a folder and a name, with the track id as
/// the way out when that name is taken.
#[derive(Debug, Clone)]
pub(crate) struct Slot {
    folder: String,
    stem: String,
    id: String,
}

impl Slot {
    pub(crate) fn new(folder: &str, stem: &str, id: &str) -> Self {
        Self {
            folder: folder.to_string(),
            stem: stem.to_string(),
            id: crate::storage::sanitize_filename(id),
        }
    }

    fn plain(&self, ext: &str) -> String {
        format!("{}/{}.{ext}", self.folder, self.stem)
    }

    fn marked(&self, ext: &str) -> String {
        format!("{}/{} [{}].{ext}", self.folder, self.stem, self.id)
    }

    fn filled_by(&self, rel: &str, ext: &str) -> bool {
        rel == self.plain(ext) || rel == self.marked(ext)
    }
}

/// Bring one song's files (`have`, all present) to its `slots`: what it
/// has afterwards, first slot first. Never empty, and never a file lost:
/// a rename that fails keeps the old place for the next try.
pub(crate) fn settle(root: &Path, have: &[String], slots: &[Slot]) -> Vec<String> {
    let Some(first) = have.first() else {
        return Vec::new();
    };
    let ext = first.rsplit_once('.').map_or("m4a", |(_, e)| e).to_string();
    let filled = |s: &Slot| have.iter().find(|h| s.filled_by(h, &ext));
    if have.len() == slots.len() && slots.iter().all(|s| filled(s).is_some()) {
        return have.to_vec();
    }
    let mut extra: Vec<String> = have
        .iter()
        .filter(|h| !slots.iter().any(|s| s.filled_by(h, &ext)))
        .cloned()
        .collect();
    let mut out: Vec<String> = Vec::new();
    for slot in slots {
        if let Some(rel) = filled(slot) {
            out.push(rel.clone());
            continue;
        }
        let mut to = slot.plain(&ext);
        if root.join(&to).exists() {
            to = slot.marked(&ext);
        }
        let target = root.join(&to);
        if let Some(parent) = target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Some(from) = extra.pop() {
            if std::fs::rename(root.join(&from), &target).is_ok() {
                drop_empty_parent(root, &from);
                out.push(to);
                continue;
            }
            extra.push(from);
        }
        let source = out.first().or(extra.first()).or(have.first());
        if source.is_some_and(|from| {
            // Only ever this song's own leftover.
            let _ = std::fs::remove_file(&target);
            std::fs::hard_link(root.join(from), &target).is_ok()
        }) {
            out.push(to);
        } else {
            drop_empty_parent(root, &to);
        }
    }
    if out.is_empty() {
        return have.to_vec();
    }
    for rel in extra {
        remove(root, &rel);
    }
    out
}

/// Delete a file, and its folder once empty.
pub(crate) fn remove(root: &Path, rel: &str) {
    // A file still open (Windows) stays behind.
    let _ = std::fs::remove_file(root.join(rel));
    drop_empty_parent(root, rel);
}

fn drop_empty_parent(root: &Path, rel: &str) {
    if let Some((folder, _)) = rel.rsplit_once('/') {
        // Fails on anything but an empty folder.
        let _ = std::fs::remove_dir(root.join(folder));
    }
}

/// A path for `rel` in `root` nothing else has.
fn free_name(root: &Path, rel: &str) -> String {
    let (stem, ext) = rel.rsplit_once('.').unwrap_or((rel, ""));
    let mut pick = rel.to_string();
    let mut n = 2;
    while root.join(&pick).exists() {
        pick = format!("{stem} ({n}).{ext}");
        n += 1;
    }
    pick
}

/// Move `files` from one folder to another, across disks too: every new
/// path by its old one. All or nothing: an error puts everything back.
pub(crate) fn move_all(
    from: &Path,
    to: &Path,
    files: &[String],
) -> Result<Vec<(String, String)>, String> {
    let probe = to.join(INCOMING);
    std::fs::create_dir_all(&probe).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir(&probe);
    let mut done: Vec<(String, String)> = Vec::new();
    let mut copied: Vec<String> = Vec::new();
    for rel in files {
        let old = from.join(rel);
        if !old.is_file() {
            continue;
        }
        let new_rel = free_name(to, rel);
        let new = to.join(&new_rel);
        let step = || -> std::io::Result<bool> {
            if let Some(parent) = new.parent() {
                std::fs::create_dir_all(parent)?;
            }
            if std::fs::rename(&old, &new).is_ok() {
                return Ok(false);
            }
            // Another disk.
            std::fs::copy(&old, &new).map(|_| true)
        };
        match step() {
            Ok(was_copied) => {
                if was_copied {
                    copied.push(rel.clone());
                }
                done.push((rel.clone(), new_rel));
            }
            Err(e) => {
                remove(to, &new_rel);
                for (old_rel, new_rel) in &done {
                    if !copied.contains(old_rel) {
                        if let Some(parent) = from.join(old_rel).parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        let _ = std::fs::rename(to.join(new_rel), from.join(old_rel));
                    }
                    remove(to, new_rel);
                }
                return Err(e.to_string());
            }
        }
    }
    for (old_rel, _) in &done {
        remove(from, old_rel);
    }
    Ok(done)
}

/// The default downloads folder: beside the library database. Another
/// database in the same place never shares files.
pub(crate) fn default_dir(library_path: &str) -> PathBuf {
    let path = Path::new(library_path);
    let name = match path.file_stem().and_then(|s| s.to_str()) {
        Some("library") | None => "downloads".to_string(),
        Some(stem) => format!("{stem}-downloads"),
    };
    path.with_file_name(name)
}

/// Free bytes on the disk of `dir`, which may not exist yet.
pub(crate) fn free_space(dir: &Path) -> Option<u64> {
    let there = dir.ancestors().find(|d| d.is_dir())?;
    fs4::available_space(there).ok()
}

/// "1.2 GB", as file managers write it.
pub(crate) fn size_text(bytes: u64) -> String {
    let b = bytes as f64;
    match bytes {
        0..=999 => format!("{bytes} B"),
        1_000..=999_999 => format!("{:.0} KB", b / 1e3),
        1_000_000..=999_999_999 => format!("{:.0} MB", b / 1e6),
        _ => format!("{:.1} GB", b / 1e9),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("yutu-dl-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(root: &Path, rel: &str, text: &str) -> String {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
        rel.to_string()
    }

    fn read(root: &Path, rel: &str) -> String {
        std::fs::read_to_string(root.join(rel)).unwrap_or_default()
    }

    #[test]
    fn names_work_on_every_system() {
        assert_eq!(label("AC/DC: Live?"), "AC_DC_ Live_");
        assert_eq!(label("../..secret. "), "_..secret");
        assert_eq!(label(" ... "), "Untitled");
        assert_eq!(label("con"), "_con");
        assert_eq!(label("Com1.mp3"), "_Com1.mp3");
        assert_eq!(label("Control"), "Control");
        assert!(label(&"歌".repeat(200)).len() <= NAME_MAX);
    }

    #[test]
    fn folders_never_collide() {
        let c = |id: &str, kind, title: &str, sub: &str| OfflineCollection {
            id: id.into(),
            kind,
            title: title.into(),
            subtitle: sub.into(),
            art_url: None,
            track_ids: Vec::new(),
            saved_at: 0,
        };
        let names = folder_names(&[
            c(
                crate::AppState::FAVORITES_ID,
                OfflineKind::Playlist,
                "Favorites",
                "",
            ),
            c("a", OfflineKind::Playlist, "Rock", ""),
            c("b", OfflineKind::Public, "rock", "Someone"),
            c("c", OfflineKind::Playlist, "Songs", ""),
            c("d", OfflineKind::Album, "Jazz", "Queen"),
        ]);
        assert_eq!(
            names,
            ["Favorites", "Rock", "rock (2)", "Songs (2)", "Queen - Jazz"]
        );
    }

    #[test]
    fn a_song_sits_in_every_folder_once_on_disk() {
        let dir = root("settle");
        let have = vec![put(&dir, ".incoming/x.m4a", "one")];
        let slot = |f: &str| Slot::new(f, "A - One", "x");
        let have = settle(&dir, &have, &[slot("Songs"), slot("Rock")]);
        assert_eq!(have, ["Songs/A - One.m4a", "Rock/A - One.m4a"]);
        assert_eq!(read(&dir, "Rock/A - One.m4a"), "one");
        // Nothing to do: the same answer.
        assert_eq!(settle(&dir, &have, &[slot("Rock"), slot("Songs")]), have);
        // One folder less: its file and the empty folder go.
        let have = settle(&dir, &have, &[slot("Rock")]);
        assert_eq!(have, ["Rock/A - One.m4a"]);
        assert!(!dir.join("Songs").exists());
        // A renamed playlist renames its folder.
        let have = settle(&dir, &have, &[slot("Metal")]);
        assert_eq!(have, ["Metal/A - One.m4a"]);
        assert!(!dir.join("Rock").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_of_the_user_is_never_touched() {
        let dir = root("theirs");
        put(&dir, "Rock/A - One.m4a", "theirs");
        let have = vec![put(&dir, ".incoming/x.m4a", "ours")];
        let slots = [Slot::new("Rock", "A - One", "x")];
        let have = settle(&dir, &have, &slots);
        assert_eq!(have, ["Rock/A - One [x].m4a"]);
        assert_eq!(settle(&dir, &have, &slots), have, "settled");
        remove(&dir, &have[0]);
        assert_eq!(read(&dir, "Rock/A - One.m4a"), "theirs");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn moving_keeps_every_file_and_the_users_own() {
        let (a, b) = (root("from"), root("to"));
        let files = vec![put(&a, "Rock/1.m4a", "1"), put(&a, "Songs/2.m4a", "2")];
        put(&a, "Songs/mine.txt", "mine");
        put(&b, "Rock/1.m4a", "other");
        let moved = move_all(&a, &b, &files).unwrap();
        assert_eq!(moved[0].1, "Rock/1 (2).m4a");
        assert_eq!(read(&b, "Rock/1 (2).m4a"), "1");
        assert_eq!(read(&b, "Rock/1.m4a"), "other");
        assert_eq!(read(&b, "Songs/2.m4a"), "2");
        assert!(!a.join("Rock").exists());
        assert_eq!(read(&a, "Songs/mine.txt"), "mine");
        let _ = std::fs::remove_dir_all(a);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn a_failed_move_puts_everything_back() {
        let (a, b) = (root("back"), root("blocked"));
        let files = vec![put(&a, "Rock/1.m4a", "1"), put(&a, "Songs/2.m4a", "2")];
        // A file where a folder must go.
        put(&b, "Songs", "in the way");
        assert!(move_all(&a, &b, &files).is_err());
        assert_eq!(read(&a, "Rock/1.m4a"), "1");
        assert_eq!(read(&a, "Songs/2.m4a"), "2");
        assert!(!b.join("Rock").exists());
        let _ = std::fs::remove_dir_all(a);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn sizes_read_like_a_file_manager() {
        assert_eq!(size_text(0), "0 B");
        assert_eq!(size_text(4_200), "4 KB");
        assert_eq!(size_text(5_600_000), "6 MB");
        assert_eq!(size_text(1_250_000_000), "1.2 GB");
    }
}
