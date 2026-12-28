//! Separated vocals on disk, so a song heard again (or the toggle
//! flipped twice) plays karaoke at once. One compressed file per
//! track id, valid only for the exact decode it came from; the folder
//! is trimmed to [`CACHE_CAP_BYTES`], least recently used first.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

/// Disk budget for cached vocals (a four minute song takes 20 to 40 MB).
pub const CACHE_CAP_BYTES: u64 = 512 * 1024 * 1024;
const MAGIC: &[u8; 8] = b"YUTUVOX1";

fn file_for(dir: &Path, key: &str) -> Option<PathBuf> {
    // Track ids are short URL-safe tokens; anything else is not cached.
    let ok = !key.is_empty()
        && key.len() <= 64
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then(|| dir.join(format!("{key}.vox")))
}

/// Cached vocals for `key` when they were separated from this exact
/// mix (`samples` long, `mix_hash`).
#[must_use]
pub fn load(dir: &Path, key: &str, samples: usize, mix_hash: u64) -> Option<Vec<i16>> {
    let path = file_for(dir, key)?;
    let mut f = std::fs::File::open(&path).ok()?;
    let mut head = [0u8; 24];
    f.read_exact(&mut head).ok()?;
    if &head[..8] != MAGIC
        || u64::from_le_bytes(head[8..16].try_into().ok()?) != samples as u64
        || u64::from_le_bytes(head[16..24].try_into().ok()?) != mix_hash
    {
        return None;
    }
    let mut raw = Vec::with_capacity(samples * 2);
    flate2::read::DeflateDecoder::new(f)
        .read_to_end(&mut raw)
        .ok()?;
    if raw.len() != samples * 2 {
        return None;
    }
    // Recently used: trimming keeps it longer.
    let _ = std::fs::File::options()
        .write(true)
        .open(&path)
        .and_then(|f| f.set_modified(std::time::SystemTime::now()));
    Some(
        raw.as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect(),
    )
}

/// Save finished vocals (temp file renamed into place), then trim.
pub fn save(dir: &Path, key: &str, vocals: &[i16], mix_hash: u64) -> Result<(), String> {
    let path = file_for(dir, key).ok_or("karaoke cache: unusable track id")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("vox.tmp");
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(MAGIC)?;
        f.write_all(&(vocals.len() as u64).to_le_bytes())?;
        f.write_all(&mix_hash.to_le_bytes())?;
        let mut z = flate2::write::DeflateEncoder::new(f, flate2::Compression::fast());
        let mut bytes = Vec::with_capacity(vocals.len() * 2);
        for s in vocals {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        z.write_all(&bytes)?;
        z.finish()?.sync_all()?;
        std::fs::rename(&tmp, &path)
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("karaoke cache: {e}"));
    }
    trim(dir, CACHE_CAP_BYTES);
    Ok(())
}

/// Delete the least recently used files until the folder fits `cap`.
pub fn trim(dir: &Path, cap: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            if !m.is_file() {
                return None;
            }
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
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

    #[test]
    fn vocals_round_trip_only_for_their_mix() {
        let d = dir("rt");
        let v: Vec<i16> = (0..1000).map(|i| (i * 37 % 2000 - 1000) as i16).collect();
        save(&d, "abc_123-X", &v, 42).unwrap();
        assert_eq!(load(&d, "abc_123-X", 1000, 42), Some(v));
        assert_eq!(load(&d, "abc_123-X", 1000, 43), None);
        assert_eq!(load(&d, "abc_123-X", 999, 42), None);
        assert_eq!(load(&d, "other", 1000, 42), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn odd_keys_are_never_paths() {
        let d = dir("keys");
        assert!(save(&d, "../x", &[0], 1).is_err());
        assert!(save(&d, "", &[0], 1).is_err());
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
        let _ = std::fs::remove_dir_all(&d);
    }
}
