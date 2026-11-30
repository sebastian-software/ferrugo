use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, OnceLock};

use signal_hook::consts::{SIGINT, SIGTERM};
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
    for signal in [SIGINT, SIGTERM] {
        flag::register_usize(signal, Arc::clone(&state.pending), signal as usize)?;
        flag::register_conditional_default(signal, Arc::clone(&state.idle))?;
    }
    Ok(())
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
