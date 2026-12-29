//! The `yutukaraoke://<job>` stream mpv plays: a 4-channel float WAV
//! (music left/right, vocals left/right) served from a [`Job`] as it is
//! decoded. Reads wait only for the decoder (many times faster than
//! playback); vocals not separated yet play inside the music channels.

use super::dsp::SAMPLE_RATE;
use super::job::{Blend, Job, FRAME_BYTES, HEADER_LEN};
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// The protocol name mpv sees.
pub const PROTOCOL: &str = "yutukaraoke";

/// Channel mask of the 4.0 layout: front left/right carry the music,
/// front center/back center the vocals (any 4-channel layout works:
/// the filter stage maps channels by index).
const CHANNEL_MASK: u32 = 0x1 | 0x2 | 0x4 | 0x100;

/// WAVE_FORMAT_EXTENSIBLE header for `frames` samples of 4 float
/// channels at the model's rate.
#[must_use]
pub fn wav_header(frames: u64) -> [u8; HEADER_LEN as usize] {
    let data = frames * FRAME_BYTES;
    // RIFF sizes are 32-bit; songs are capped far below this.
    let data32 = u32::try_from(data).unwrap_or(u32::MAX - 60);
    let mut h = Vec::with_capacity(HEADER_LEN as usize);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(data32 + 60).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&40u32.to_le_bytes());
    h.extend_from_slice(&0xFFFEu16.to_le_bytes()); // extensible
    h.extend_from_slice(&4u16.to_le_bytes()); // channels
    h.extend_from_slice(&(SAMPLE_RATE as u32).to_le_bytes());
    h.extend_from_slice(&((SAMPLE_RATE as u64 * FRAME_BYTES) as u32).to_le_bytes());
    h.extend_from_slice(&(FRAME_BYTES as u16).to_le_bytes()); // block align
    h.extend_from_slice(&32u16.to_le_bytes()); // bits
    h.extend_from_slice(&22u16.to_le_bytes()); // extension size
    h.extend_from_slice(&32u16.to_le_bytes()); // valid bits
    h.extend_from_slice(&CHANNEL_MASK.to_le_bytes());
    // KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
    h.extend_from_slice(&[
        0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b,
        0x71,
    ]);
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data32.to_le_bytes());
    let mut out = [0u8; HEADER_LEN as usize];
    out.copy_from_slice(&h);
    out
}

/// Jobs mpv may open, by id.
fn streams() -> &'static Mutex<HashMap<u64, Arc<Job>>> {
    static STREAMS: OnceLock<Mutex<HashMap<u64, Arc<Job>>>> = OnceLock::new();
    STREAMS.get_or_init(Default::default)
}

/// Make `job` playable as [`url`]`(job.id)`.
pub fn publish(job: &Arc<Job>) {
    if let Ok(mut m) = streams().lock() {
        m.insert(job.id, Arc::clone(job));
    }
}

/// Forget a job: open streams keep reading it until mpv closes them.
pub fn unpublish(id: u64) {
    if let Ok(mut m) = streams().lock() {
        m.remove(&id);
    }
}

#[must_use]
pub fn url(id: u64) -> String {
    format!("{PROTOCOL}://{id}")
}

/// One open stream.
struct Reader {
    job: Arc<Job>,
    pos: AtomicU64,
    cancel: AtomicBool,
    /// This reader's vocals fade (mpv reads from one thread at a time).
    blend: Mutex<Blend>,
}

/// Register the protocol on one mpv handle (once per handle).
pub fn register(mpv: &libmpv2::Mpv) -> Result<(), String> {
    let name = std::ffi::CString::new(PROTOCOL).map_err(|e| e.to_string())?;
    // SAFETY: the handle is live for this call; mpv copies the name and
    // keeps the callback, which only touches the global job table.
    let rc = unsafe {
        libmpv2_sys::mpv_stream_cb_add_ro(
            mpv.ctx.as_ptr(),
            name.as_ptr(),
            std::ptr::null_mut(),
            Some(open),
        )
    };
    if rc < 0 {
        return Err(format!("karaoke stream registration failed ({rc})"));
    }
    Ok(())
}

unsafe extern "C" fn open(
    _user: *mut c_void,
    uri: *mut c_char,
    info: *mut libmpv2_sys::mpv_stream_cb_info,
) -> c_int {
    const FAILED: c_int = libmpv2_sys::mpv_error_MPV_ERROR_LOADING_FAILED;
    if uri.is_null() || info.is_null() {
        return FAILED;
    }
    // SAFETY: mpv passes a NUL-terminated URI valid for this call.
    let uri = unsafe { CStr::from_ptr(uri) }.to_string_lossy();
    let Some(id) = uri
        .strip_prefix(PROTOCOL)
        .and_then(|r| r.strip_prefix("://"))
        .and_then(|r| r.parse::<u64>().ok())
    else {
        return FAILED;
    };
    let Some(job) = streams().lock().ok().and_then(|m| m.get(&id).cloned()) else {
        return FAILED;
    };
    let reader = Box::new(Reader {
        job,
        pos: AtomicU64::new(0),
        cancel: AtomicBool::new(false),
        blend: Mutex::new(Blend::default()),
    });
    // SAFETY: `info` is valid for this call; the cookie is released in
    // `close`, which mpv calls exactly once.
    unsafe {
        (*info).cookie = Box::into_raw(reader).cast();
        (*info).read_fn = Some(read);
        (*info).seek_fn = Some(seek);
        (*info).size_fn = Some(size);
        (*info).close_fn = Some(close);
        (*info).cancel_fn = Some(cancel);
    }
    0
}

/// SAFETY (all callbacks): `cookie` is the `Reader` boxed in `open`,
/// alive until `close`.
unsafe fn reader<'a>(cookie: *mut c_void) -> &'a Reader {
    unsafe { &*cookie.cast::<Reader>() }
}

unsafe extern "C" fn read(cookie: *mut c_void, buf: *mut c_char, nbytes: u64) -> i64 {
    let r = unsafe { reader(cookie) };
    if buf.is_null() {
        return -1;
    }
    let len = usize::try_from(nbytes).unwrap_or(usize::MAX).min(1 << 20);
    // SAFETY: mpv hands a writable buffer of `nbytes`.
    let out = unsafe { std::slice::from_raw_parts_mut(buf.cast::<u8>(), len) };
    let pos = r.pos.load(Ordering::Relaxed);
    let mut blend = r
        .blend
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match r.job.read(pos, out, &r.cancel, &mut blend) {
        Some(n) => {
            r.pos.store(pos + n as u64, Ordering::Relaxed);
            n as i64
        }
        None => -1,
    }
}

unsafe extern "C" fn seek(cookie: *mut c_void, offset: i64) -> i64 {
    let r = unsafe { reader(cookie) };
    let Ok(pos) = u64::try_from(offset) else {
        return i64::from(libmpv2_sys::mpv_error_MPV_ERROR_GENERIC);
    };
    r.pos.store(pos, Ordering::Relaxed);
    let mut blend = r
        .blend
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    r.job.seek_to(pos, &mut blend);
    offset
}

unsafe extern "C" fn size(cookie: *mut c_void) -> i64 {
    let r = unsafe { reader(cookie) };
    match r.job.total_bytes(&r.cancel) {
        Some(n) => i64::try_from(n).unwrap_or(i64::MAX),
        None => i64::from(libmpv2_sys::mpv_error_MPV_ERROR_UNSUPPORTED),
    }
}

unsafe extern "C" fn close(cookie: *mut c_void) {
    // SAFETY: mpv calls close once; the box came from `open`.
    drop(unsafe { Box::from_raw(cookie.cast::<Reader>()) });
}

unsafe extern "C" fn cancel(cookie: *mut c_void) {
    let r = unsafe { reader(cookie) };
    r.cancel.store(true, Ordering::Relaxed);
    r.job.notify();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_describes_four_float_channels() {
        let h = wav_header(44_100);
        assert_eq!(&h[0..4], b"RIFF");
        assert_eq!(
            u32::from_le_bytes(h[4..8].try_into().unwrap()),
            44_100 * 16 + 60
        );
        assert_eq!(&h[8..16], b"WAVEfmt ");
        assert_eq!(u16::from_le_bytes([h[22], h[23]]), 4);
        assert_eq!(u32::from_le_bytes(h[24..28].try_into().unwrap()), 44_100);
        assert_eq!(&h[60..64], b"data");
        assert_eq!(
            u32::from_le_bytes(h[64..68].try_into().unwrap()),
            44_100 * 16
        );
    }
}
