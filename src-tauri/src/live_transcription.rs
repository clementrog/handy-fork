//! Live draft subtitles.
//!
//! While the user is recording, this module forwards the live microphone audio
//! to an on-device transcriber and emits partial guesses to the recording
//! overlay as a `live-subtitle` event. It is a **trust signal only**: the text
//! is never pasted and never feeds the final `tm.transcribe(samples)` pipeline.
//!
//! The feature is gated behind the experimental setting *and* runtime
//! availability of the platform transcriber. On any unsupported platform, or
//! when the engine is missing/unavailable, every entry point is a cheap no-op
//! and normal dictation is completely unaffected.

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod backend {
    use crate::settings::get_settings;
    use log::debug;
    use std::ffi::{c_char, CStr, CString};
    use std::os::raw::c_float;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, OnceLock};
    use tauri::{AppHandle, Emitter, Manager};

    type SubtitleCallback = extern "C" fn(*const c_char, bool);

    extern "C" {
        fn handy_live_stt_available(locale: *const c_char) -> bool;
        fn handy_live_stt_start(locale: *const c_char, callback: SubtitleCallback) -> bool;
        fn handy_live_stt_feed(samples: *const c_float, len: usize);
        fn handy_live_stt_stop();
    }

    /// Set once at startup so the C callback (which has no user context) can
    /// reach the app to emit events.
    static APP: OnceLock<AppHandle> = OnceLock::new();
    /// True only while a live session is running, so `feed` stays free when idle.
    static SESSION_ACTIVE: AtomicBool = AtomicBool::new(false);

    #[derive(Clone, serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct LiveSubtitlePayload {
        text: String,
        is_final: bool,
    }

    /// Invoked by the Swift bridge on the recognizer's queue with each partial
    /// or finalized span. Must not panic across the FFI boundary.
    extern "C" fn on_subtitle(text: *const c_char, is_final: bool) {
        if text.is_null() {
            return;
        }
        if !SESSION_ACTIVE.load(Ordering::Relaxed) {
            return;
        }
        let text = unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned();
        if let Some(app) = APP.get() {
            if let Some(overlay) = app.get_webview_window("recording_overlay") {
                let _ = overlay.emit("live-subtitle", LiveSubtitlePayload { text, is_final });
            }
        }
    }

    pub fn init(app: &AppHandle) {
        let _ = APP.set(app.clone());
    }

    /// Maps the app's transcription language setting to a locale string the
    /// platform transcriber understands ("auto" defers to the system locale).
    fn locale_for(app: &AppHandle) -> String {
        let lang = get_settings(app).selected_language;
        if lang.trim().is_empty() {
            "auto".to_string()
        } else {
            lang
        }
    }

    /// Whether live subtitles should run: experimental features on, and the
    /// platform reports an on-device transcriber for the current locale.
    pub fn is_enabled(app: &AppHandle) -> bool {
        if !get_settings(app).experimental_enabled {
            return false;
        }
        let locale = match CString::new(locale_for(app)) {
            Ok(c) => c,
            Err(_) => return false,
        };
        unsafe { handy_live_stt_available(locale.as_ptr()) }
    }

    pub fn start_session(app: &AppHandle) {
        if !is_enabled(app) {
            return;
        }
        // A natively streaming model already owns the Live panel's text; a
        // second producer would interleave with it. Subtitles exist for the
        // models that can't stream.
        if app
            .try_state::<Arc<crate::managers::transcription::TranscriptionManager>>()
            .map(|tm| tm.is_streaming())
            .unwrap_or(false)
        {
            debug!("Live subtitles skipped: the selected model streams natively");
            return;
        }
        // Tear down any prior session first.
        if SESSION_ACTIVE.swap(true, Ordering::SeqCst) {
            unsafe { handy_live_stt_stop() };
        }
        let locale = match CString::new(locale_for(app)) {
            Ok(c) => c,
            Err(_) => {
                SESSION_ACTIVE.store(false, Ordering::SeqCst);
                return;
            }
        };
        let started = unsafe { handy_live_stt_start(locale.as_ptr(), on_subtitle) };
        if !started {
            SESSION_ACTIVE.store(false, Ordering::SeqCst);
            debug!("Live subtitle session failed to start");
        } else {
            debug!("Live subtitle session started");
        }
    }

    pub fn feed(samples: &[f32]) {
        if !SESSION_ACTIVE.load(Ordering::Relaxed) || samples.is_empty() {
            return;
        }
        unsafe { handy_live_stt_feed(samples.as_ptr(), samples.len()) };
    }

    pub fn stop_session() {
        if SESSION_ACTIVE.swap(false, Ordering::SeqCst) {
            unsafe { handy_live_stt_stop() };
            debug!("Live subtitle session stopped");
        }
    }
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
mod backend {
    use tauri::AppHandle;

    pub fn init(_app: &AppHandle) {}
    pub fn is_enabled(_app: &AppHandle) -> bool {
        false
    }
    pub fn start_session(_app: &AppHandle) {}
    pub fn feed(_samples: &[f32]) {}
    pub fn stop_session() {}
}

pub use backend::*;
