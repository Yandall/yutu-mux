//! Separated vocals on disk, so a song heard again (or the toggle
//! flipped twice) plays karaoke at once. One file per track id, coded
//! with [`super::vox`] (12-bit, about 12 MB for four minutes), valid
//! only for the exact decode it came from; the folder is trimmed to
//! [`CACHE_CAP_BYTES`], least recently used first.

use super::job::{read_at, write_at};
use super::vox;
use std::fs::File;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

/// Disk budget for cached vocals (a four minute song takes up to
/// about 12 MB).
pub const CACHE_CAP_BYTES: u64 = 512 * 1024 * 1024;
/// The lead vocal model's vocals, in their own folder under the cache
/// (the same track has both); [`trim`] counts both against one budget.
pub const LEAD_DIR: &str = "lead";

/// Bumped whenever the stored vocals change meaning (2: low end
/// protected, [`super::dsp::LOW_END_HZ`]; 3: the [`vox`] codec).
const MAGIC: &[u8; 8] = b"YUTUVOX3";

fn file_for(dir: &Path, key: &str) -> Option<PathBuf> {
    // Track ids are short URL-safe tokens; anything else is not cached.
    let ok = !key.is_empty()
        && key.len() <= 64
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then(|| dir.join(format!("{key}.vox")))
}

/// Whether `key` has cached vocals (of any decode).
#[must_use]
pub fn exists(dir: &Path, key: &str) -> bool {
    file_for(dir, key).is_some_and(|p| p.is_file())
}

/// Copy cached vocals for `key` into `out` when they were separated
/// from this exact mix (`samples` i16 values long, `mix_hash`). On a
/// miss `out` may hold partial data: the caller clears it.
#[must_use]
pub fn load(dir: &Path, key: &str, samples: usize, mix_hash: u64, out: &File) -> bool {
    let Some(path) = file_for(dir, key) else {
        return false;
    };
    let Ok(mut f) = File::open(&path) else {
        return false;
    };
    let mut head = [0u8; 24];
    if f.read_exact(&mut head).is_err()
        || &head[..8] != MAGIC
        || head[8..16] != (samples as u64).to_le_bytes()
        || head[16..24] != mix_hash.to_le_bytes()
    {
        return false;
    }
    if !samples.is_multiple_of(2) {
        return false;
    }
    let mut r = vox::BitReader::new(std::io::BufReader::new(f));
    let frames = samples / 2;
    let mut at = 0;
    while at < frames {
        let len = (frames - at).min(vox::BLOCK);
        let Some(block) = vox::get_block(&mut r, len) else {
            return false;
        };
        let bytes: Vec<u8> = block.iter().flat_map(|v| v.to_le_bytes()).collect();
        if write_at(out, &bytes, at as u64 * 4).is_err() {
            return false;
        }
        at += len;
    }
    // Recently used: trimming keeps it longer.
    let _ = File::options()
        .write(true)
        .open(&path)
        .and_then(|f| f.set_modified(std::time::SystemTime::now()));
    true
}

/// Save finished vocals (`samples` i16 values of `src`; a temp file
/// renamed into place), then trim.
pub fn save(
    dir: &Path,
    key: &str,
    src: &File,
    samples: usize,
    mix_hash: u64,
) -> Result<(), String> {
    let path = file_for(dir, key).ok_or("karaoke cache: unusable track id")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("vox.tmp");
    let result = (|| {
        let mut f = File::create(&tmp)?;
        f.write_all(MAGIC)?;
        f.write_all(&(samples as u64).to_le_bytes())?;
        f.write_all(&mix_hash.to_le_bytes())?;
        let mut w = vox::BitWriter::new(std::io::BufWriter::new(f));
        let frames = samples / 2;
        let mut buf = vec![0u8; vox::BLOCK * 4];
        let mut at = 0;
        while at < frames {
            let len = (frames - at).min(vox::BLOCK);
            read_at(src, &mut buf[..len * 4], at as u64 * 4)?;
            let block: Vec<i16> = buf[..len * 4]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| i16::from_le_bytes(*b))
                .collect();
            vox::put_block(&mut w, &block)?;
            at += len;
        }
        w.finish()?
            .into_inner()
            .map_err(|e| e.into_error())?
            .sync_all()?;
        std::fs::rename(&tmp, &path)
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("karaoke cache: {e}"));
    }
    Ok(())
}

/// Delete the least recently used files until the folder (with its
/// [`LEAD_DIR`]) fits `cap`.
pub fn trim(dir: &Path, cap: u64) {
    let list = |d: &Path| -> Vec<(std::time::SystemTime, u64, PathBuf)> {
        let Ok(entries) = std::fs::read_dir(d) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                if !m.is_file() {
                    return None;
                }
                Some((m.modified().ok()?, m.len(), e.path()))
            })
            .collect()
    };
    let mut files = list(dir);
    files.extend(list(&dir.join(LEAD_DIR)));
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort_by_key(|f| f.0);
    for (_, len, path) in files {
        if total <= cap {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("yutu-vox-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn file_with(d: &Path, name: &str, bytes: &[u8]) -> File {
        std::fs::create_dir_all(d).unwrap();
        let p = d.join(name);
        std::fs::write(&p, bytes).unwrap();
        File::options().read(true).write(true).open(p).unwrap()
    }

    #[test]
    fn vocals_round_trip_only_for_their_mix() {
        let d = dir("rt");
        // On the 12-bit grid, so they come back exactly.
        let v: Vec<u8> = (0..1000)
            .flat_map(|i| (((i * 37 % 2000 - 1000) * 16) as i16).to_le_bytes())
            .collect();
        let src = file_with(&d.join("work"), "src", &v);
        save(&d, "abc_123-X", &src, 1000, 42).unwrap();
        assert!(exists(&d, "abc_123-X"));
        let out = file_with(&d.join("work"), "out", &[]);
        assert!(load(&d, "abc_123-X", 1000, 42, &out));
        assert_eq!(std::fs::read(d.join("work/out")).unwrap(), v);
        assert!(!load(&d, "abc_123-X", 1000, 43, &out));
        assert!(!load(&d, "abc_123-X", 999, 42, &out));
        assert!(!load(&d, "other", 1000, 42, &out));
        assert!(!exists(&d, "other"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn odd_keys_are_never_paths() {
        let d = dir("keys");
        let src = file_with(&d.join("work"), "src", &[0, 0]);
        assert!(save(&d, "../x", &src, 1, 1).is_err());
        assert!(save(&d, "", &src, 1, 1).is_err());
        assert!(!exists(&d, "../work/src"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn trimming_drops_the_oldest_first() {
        let d = dir("trim");
        std::fs::create_dir_all(&d).unwrap();
        let old = d.join("a.vox");
        std::fs::write(&old, vec![0u8; 100]).unwrap();
        let f = std::fs::File::options().write(true).open(&old).unwrap();
        f.set_modified(std::time::SystemTime::UNIX_EPOCH).unwrap();
        std::fs::write(d.join("b.vox"), vec![0u8; 100]).unwrap();
        trim(&d, 150);
        assert!(!old.exists());
        assert!(d.join("b.vox").exists());
        // The lead vocal folder shares the budget.
        std::fs::create_dir_all(d.join(LEAD_DIR)).unwrap();
        std::fs::write(d.join(LEAD_DIR).join("c.vox"), vec![0u8; 100]).unwrap();
        trim(&d, 150);
        assert_eq!(
            usize::from(d.join("b.vox").exists()) + usize::from(d.join("lead/c.vox").exists()),
            1
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
