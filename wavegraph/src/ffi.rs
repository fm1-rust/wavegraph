//! C embedding API for a host controlled by a connected Unix stream socket.

use crate::{CompiledPatch, Host, OutputMode, RACK_3389};
use alloc::ffi::CString;
use core::{
    cell::RefCell,
    ffi::{c_char, c_int},
    panic::AssertUnwindSafe,
    ptr, slice, str,
    time::Duration,
};
use std::{
    io,
    os::fd::{FromRawFd as _, OwnedFd},
    panic::catch_unwind,
};

/// Status returned by the WaveGraph C API.
pub type WavegraphStatus = i32;
/// The operation completed.
pub const WAVEGRAPH_OK: WavegraphStatus = 0;
/// Invalid argument, such as a missing output slot or an unsuitable socket.
pub const WAVEGRAPH_INVALID_ARGUMENT: WavegraphStatus = 1;
/// The source, native node options or compiled graph could not be used.
pub const WAVEGRAPH_INVALID_PATCH: WavegraphStatus = 2;
/// Shutdown was requested. Retry with the same live handle.
pub const WAVEGRAPH_TIMEOUT: WavegraphStatus = 3;
/// A runtime, audio or system error occurred.
pub const WAVEGRAPH_ERROR: WavegraphStatus = 4;

/// Opaque owner of the audio engine, its DSP worker and its Tokio runtime.
#[derive(Debug)]
pub struct WavegraphHost(Host);

/// Opaque, immutable compiled patch. A patch can start multiple hosts.
#[derive(Debug)]
pub struct WavegraphPatch(CompiledPatch);

thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::default();
}

fn boundary(f: impl FnOnce() -> io::Result<()>) -> WavegraphStatus {
    let (status, message) = match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(())) => return WAVEGRAPH_OK,
        Ok(Err(error)) => {
            let status = match error.kind() {
                io::ErrorKind::InvalidInput => WAVEGRAPH_INVALID_ARGUMENT,
                io::ErrorKind::InvalidData => WAVEGRAPH_INVALID_PATCH,
                io::ErrorKind::TimedOut => WAVEGRAPH_TIMEOUT,
                _ => WAVEGRAPH_ERROR,
            };
            (status, error.to_string())
        }
        Err(_) => (WAVEGRAPH_ERROR, "WaveGraph panicked".into()),
    };
    // Source diagnostics can include arbitrary input, including embedded NUL.
    let message = CString::new(message.replace('\0', "\\0")).unwrap_or_default();
    LAST_ERROR.with(|slot| slot.replace(message));
    status
}

/// Return the last failure on this thread as a borrowed NUL-terminated UTF-8
/// string. It is empty before the first failure. Copy it before the next failed
/// call on this thread or before the thread exits.
#[unsafe(no_mangle)]
pub extern "C" fn wavegraph_last_error() -> *const c_char {
    LAST_ERROR.with(|slot| slot.borrow().as_ptr())
}

// SAFETY: a non-null, aligned out must point to a writable pointer slot.
unsafe fn create_handle<T>(
    out: *mut *mut T,
    create: impl FnOnce() -> io::Result<T>,
) -> WavegraphStatus {
    boundary(|| {
        if out.is_null() || !out.is_aligned() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid output pointer",
            ));
        }
        // SAFETY: the caller supplies a writable, exclusive output slot.
        unsafe { out.write(ptr::null_mut()) };
        let handle = Box::new(create()?);
        // SAFETY: ownership transfers to the caller only after successful construction.
        unsafe { out.write(Box::into_raw(handle)) };
        Ok(())
    })
}

// SAFETY: a nonempty source must be readable for len bytes in one allocation
// and remain unmodified until this function returns.
unsafe fn compile_source(source: *const u8, len: usize) -> io::Result<CompiledPatch> {
    let bytes = if len == 0 {
        &[]
    } else {
        if source.is_null() || len > isize::MAX as usize {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid source buffer",
            ));
        }
        // SAFETY: the caller provides the live allocation. u8 has alignment one.
        unsafe { slice::from_raw_parts(source, len) }
    };
    let source =
        str::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    crate::compile(source)
}

/// Compile len UTF-8 bytes of .wg source into a reusable patch. The caller
/// can release the source at return. Native constructor options are checked
/// when the host starts. Release the result with wavegraph_patch_free.
///
/// # Safety
/// out must address a writable, aligned pointer slot. A nonempty source must
/// be readable for len bytes in one allocation, disjoint from out and unmodified
/// during the call. The slot receives NULL on failure. No NUL terminator is required.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wavegraph_compile(
    source: *const u8,
    len: usize,
    out: *mut *mut WavegraphPatch,
) -> WavegraphStatus {
    // SAFETY: the caller supplies the source allocation and output slot.
    unsafe { create_handle(out, || compile_source(source, len).map(WavegraphPatch)) }
}

/// Release a compiled patch. Passing NULL is valid. Hosts already started
/// from this patch own their copies and may continue running.
///
/// # Safety
/// A non-null pointer must come from wavegraph_compile, be live, and have
/// no concurrent users. Release it exactly once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wavegraph_patch_free(patch: *mut WavegraphPatch) {
    if !patch.is_null() {
        // SAFETY: the caller returns sole ownership of the original Box.
        drop(unsafe { Box::from_raw(patch) });
    }
}

/// Start a host with a compiled patch, or the factory 3389 rack if patch is
/// NULL. Use 30 through 300 BPM. Set headless to true for clocked playback
/// without an audio device. On success, the DSP is bound and RPC is attached.
/// Device output follows hotplug and may come online after startup.
///
/// Supply one end of a connected AF_UNIX SOCK_STREAM socketpair and use its
/// peer for WaveGraph Remote. The host duplicates fd. The caller owns fd on
/// every return and can close it immediately. Leave the host endpoint and its
/// nonblocking flag under the host's exclusive control while it is running.
/// The patch can be freed on return.
///
/// # Safety
/// A non-null patch must be a live handle from wavegraph_compile, valid for
/// this call. out must address a writable, aligned pointer slot disjoint from
/// the patch. It receives a new owned host on success and NULL on failure.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wavegraph_host_start(
    fd: c_int,
    patch: *const WavegraphPatch,
    bpm: u16,
    headless: bool,
    out: *mut *mut WavegraphHost,
) -> WavegraphStatus {
    // SAFETY: the caller supplies the output slot and optional live patch.
    unsafe {
        create_handle(out, || {
            let patch = match patch.as_ref() {
                Some(patch) => patch.0.clone(),
                None => crate::compile(RACK_3389)?,
            };
            start(fd, patch, bpm, headless)
        })
    }
}

/// Compile len UTF-8 bytes of .wg source and start a host in one call.
/// The caller can release the source at return. Socket, tempo, output mode
/// and host ownership follow wavegraph_host_start.
///
/// # Safety
/// out must be a writable, aligned pointer slot. A nonempty source must
/// be readable for len bytes in one allocation, disjoint from out, and
/// unmodified during this call. No NUL terminator is required.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wavegraph_host_start_source(
    fd: c_int,
    source: *const u8,
    len: usize,
    bpm: u16,
    headless: bool,
    out: *mut *mut WavegraphHost,
) -> WavegraphStatus {
    // SAFETY: the caller supplies the source allocation and output slot.
    unsafe {
        create_handle(out, || {
            start(fd, compile_source(source, len)?, bpm, headless)
        })
    }
}

fn start(fd: c_int, patch: CompiledPatch, bpm: u16, headless: bool) -> io::Result<WavegraphHost> {
    if !(30..=300).contains(&bpm) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "tempo must be between 30 and 300 BPM",
        ));
    }
    let mode = if headless {
        OutputMode::Headless
    } else {
        OutputMode::Device
    };
    // Validate the C integer in the kernel before creating a Rust fd. Keep
    // standard I/O descriptor numbers available to the embedding application.
    // SAFETY: F_DUPFD_CLOEXEC takes an integer minimum fd as its third argument.
    let copy = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
    if copy < 0 {
        let error = io::Error::last_os_error();
        return Err(if error.raw_os_error() == Some(libc::EBADF) {
            io::Error::new(io::ErrorKind::InvalidInput, error)
        } else {
            error
        });
    }
    // SAFETY: the kernel returned a new descriptor owned solely by this call.
    let owned = unsafe { OwnedFd::from_raw_fd(copy) };
    Host::start_unix(patch, bpm, mode, owned).map(WavegraphHost)
}

/// Request graceful shutdown and wait up to timeout_ms for the runtime and DSP
/// work to finish. Zero polls. WAVEGRAPH_TIMEOUT leaves the handle in place
/// for retry. The final OS thread join includes thread-local destructors and
/// can take additional time. On completion, including a terminal worker error,
/// this releases the host and clears its slot. A slot already holding NULL
/// succeeds. Call this even if the remote peer initiated shutdown.
///
/// # Safety
/// slot must point to a writable, aligned slot holding NULL or a live host
/// returned by this API. The caller must have exclusive use of that host and
/// slot during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wavegraph_host_shutdown(
    slot: *mut *mut WavegraphHost,
    timeout_ms: u32,
) -> WavegraphStatus {
    boundary(|| {
        if slot.is_null() || !slot.is_aligned() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid host slot",
            ));
        }
        // SAFETY: the caller exclusively holds this live slot and its handle.
        let host = unsafe { *slot };
        let Some(handle) = (unsafe { host.as_mut() }) else {
            return Ok(());
        };
        let result = handle
            .0
            .shutdown_timeout(Duration::from_millis(u64::from(timeout_ms)));
        if matches!(result, Ok(false)) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        // SAFETY: shutdown is terminal. Clear the slot and reclaim its owned Box.
        unsafe {
            slot.write(ptr::null_mut());
            drop(Box::from_raw(host));
        }
        // Reserve WAVEGRAPH_TIMEOUT for a deadline where the handle is retained.
        result.map(|_| ()).map_err(io::Error::other)
    })
}
