use std::io;
use std::mem::MaybeUninit;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, OnceLock};

use nix::libc;
use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};
use signal_hook::{flag, low_level};

static STATE: OnceLock<SignalState> = OnceLock::new();

struct SignalState {
    idle: Arc<AtomicBool>,
    pending: Arc<AtomicUsize>,
}

pub(super) fn install() -> io::Result<()> {
    let state = STATE.get_or_init(|| SignalState {
        idle: Arc::new(AtomicBool::new(true)),
        pending: Arc::new(AtomicUsize::new(0)),
    });
    for signal in [SIGHUP, SIGINT, SIGQUIT, SIGTERM] {
        if !signal_was_ignored(signal)? {
            flag::register_usize(signal, Arc::clone(&state.pending), signal as usize)?;
            flag::register_conditional_default(signal, Arc::clone(&state.idle))?;
        }
    }
    Ok(())
}

// Preserve dispositions inherited from launchers such as nohup and shells.
#[allow(unsafe_code)]
fn signal_was_ignored(signal: libc::c_int) -> io::Result<bool> {
    let mut previous = MaybeUninit::<libc::sigaction>::uninit();
    // SAFETY: null requests a read-only query. `previous` points to aligned,
    // writable storage that sigaction initializes on success.
    unsafe {
        if libc::sigaction(signal, ptr::null(), previous.as_mut_ptr()) == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(previous.assume_init().sa_sigaction == libc::SIG_IGN)
    }
}

pub(super) struct ActiveMeasurement(Option<&'static SignalState>);

impl ActiveMeasurement {
    pub(super) fn begin() -> Self {
        let state = STATE.get();
        if let Some(state) = state {
            state.idle.store(false, SeqCst);
        }
        Self(state)
    }

    pub(super) fn interrupted(&self) -> bool {
        self.0.is_some_and(|state| state.pending.load(SeqCst) != 0)
    }
}

impl Drop for ActiveMeasurement {
    fn drop(&mut self) {
        if let Some(state) = self.0 {
            // The measurement has cleaned up its group. Restore normal
            // signal behavior and terminate by the original signal.
            state.idle.store(true, SeqCst);
            let signal = state.pending.load(SeqCst) as i32;
            if signal != 0 {
                let _ = low_level::emulate_default_handler(signal);
            }
        }
    }
}
