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
    use std::sync::{Mutex, OnceLock};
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

    /// What the draft showed during one recording, kept the way the overlay
    /// builds it (finalized spans accumulate, the volatile tail is replaced),
    /// so the dictation timing line can say how late and how right it was.
    static PREVIEW: Mutex<super::PreviewLog> = Mutex::new(super::PreviewLog::new());

    fn preview() -> std::sync::MutexGuard<'static, super::PreviewLog> {
        PREVIEW
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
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
        if !text.trim().is_empty() {
            crate::dictation_timing::mark("first_preview");
            crate::dictation_timing::mark_latest("last_preview");
        }
        preview().record(&text, is_final, crate::dictation_timing::elapsed_ms());
        if let Some(app) = APP.get() {
            if let Some(overlay) = app.get_webview_window("recording_overlay") {
                let _ = overlay.emit("live-subtitle", LiveSubtitlePayload { text, is_final });
            }
        }
    }

    pub fn init(app: &AppHandle) {
        let _ = APP.set(app.clone());
        // Availability is resolved asynchronously on the Swift side (locale
        // support, on-device assets). Ask once at startup so the answer is
        // already cached by the first recording instead of costing it the
        // fallback.
        let _ = is_enabled(app);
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

    /// Begin a draft-subtitle session, reporting whether it actually started.
    ///
    /// The caller decides whether subtitles own the overlay's live text for
    /// this recording (see `actions::live_text_source`) and must not call this
    /// for a recording that streams natively. A `false` return means the
    /// caller has to fall back: showing the Live panel for a session that
    /// never starts leaves an empty card up for the whole dictation.
    pub fn start_session(app: &AppHandle) -> bool {
        if !is_enabled(app) {
            return false;
        }
        // Tear down any prior session first.
        if SESSION_ACTIVE.swap(true, Ordering::SeqCst) {
            unsafe { handy_live_stt_stop() };
        }
        let locale = match CString::new(locale_for(app)) {
            Ok(c) => c,
            Err(_) => {
                SESSION_ACTIVE.store(false, Ordering::SeqCst);
                return false;
            }
        };
        *preview() = super::PreviewLog::new();
        let started = unsafe { handy_live_stt_start(locale.as_ptr(), on_subtitle) };
        if !started {
            SESSION_ACTIVE.store(false, Ordering::SeqCst);
            debug!("Live subtitle session failed to start");
        } else {
            debug!("Live subtitle session started");
        }
        started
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

    /// The draft shown during the recording that just ended, if one ran.
    pub fn take_preview() -> Option<super::PreviewLog> {
        let log = std::mem::replace(&mut *preview(), super::PreviewLog::new());
        (log.updates > 0).then_some(log)
    }
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
mod backend {
    use tauri::AppHandle;

    pub fn init(_app: &AppHandle) {}
    pub fn is_enabled(_app: &AppHandle) -> bool {
        false
    }
    pub fn start_session(_app: &AppHandle) -> bool {
        false
    }
    pub fn feed(_samples: &[f32]) {}
    pub fn stop_session() {}
    pub fn take_preview() -> Option<super::PreviewLog> {
        None
    }
}

pub use backend::*;

/// The draft text of one recording and how it moved, for the timing line.
pub struct PreviewLog {
    committed: String,
    tentative: String,
    pub updates: u32,
    /// Updates that rewrote the unfinished tail instead of extending it.
    pub tail_rewrites: u32,
    /// (milliseconds since the trigger, words on screen) at each update.
    curve: Vec<(u128, usize)>,
}

impl PreviewLog {
    const MAX_CURVE_POINTS: usize = 400;

    pub const fn new() -> Self {
        Self {
            committed: String::new(),
            tentative: String::new(),
            updates: 0,
            tail_rewrites: 0,
            curve: Vec::new(),
        }
    }

    pub fn record(&mut self, text: &str, is_final: bool, elapsed_ms: Option<u128>) {
        self.updates += 1;
        if is_final {
            if !self.committed.is_empty() {
                self.committed.push(' ');
            }
            self.committed.push_str(text);
            self.tentative.clear();
        } else {
            if !self.tentative.is_empty() && !text.starts_with(self.tentative.as_str()) {
                self.tail_rewrites += 1;
            }
            self.tentative = text.to_string();
        }
        if let Some(ms) = elapsed_ms {
            if self.curve.len() < Self::MAX_CURVE_POINTS {
                self.curve
                    .push((ms, self.text().split_whitespace().count()));
            }
        }
    }

    /// The whole draft as the overlay shows it.
    pub fn text(&self) -> String {
        match (self.committed.is_empty(), self.tentative.is_empty()) {
            (false, false) => format!("{} {}", self.committed, self.tentative),
            (false, true) => self.committed.clone(),
            _ => self.tentative.clone(),
        }
    }

    /// `ms:words` pairs, one per update, for reading the lag off the log.
    pub fn curve(&self) -> String {
        self.curve
            .iter()
            .map(|(ms, words)| format!("{ms}:{words}"))
            .collect::<Vec<_>>()
            .join(",")
    }

    /// Share of the final transcript's words that the draft also had, in the
    /// same order (longest common subsequence over lowercased words without
    /// punctuation). 1.0 means every final word was on screen.
    pub fn agreement_with(&self, final_text: &str) -> Option<f32> {
        fn words(text: &str) -> Vec<String> {
            text.split_whitespace()
                .map(|w| {
                    w.chars()
                        .filter(|c| c.is_alphanumeric())
                        .flat_map(char::to_lowercase)
                        .collect::<String>()
                })
                .filter(|w| !w.is_empty())
                .collect()
        }
        let draft = words(&self.text());
        let wanted = words(final_text);
        if wanted.is_empty() {
            return None;
        }
        let mut previous = vec![0usize; draft.len() + 1];
        for word in &wanted {
            let mut current = vec![0usize; draft.len() + 1];
            for (i, shown) in draft.iter().enumerate() {
                current[i + 1] = if shown == word {
                    previous[i] + 1
                } else {
                    current[i].max(previous[i + 1])
                };
            }
            previous = current;
        }
        Some(previous[draft.len()] as f32 / wanted.len() as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::PreviewLog;

    #[test]
    fn the_draft_is_built_the_way_the_overlay_builds_it() {
        let mut log = PreviewLog::new();
        log.record("bon", false, Some(900));
        log.record("bonjour", false, Some(1100));
        log.record("Bonjour tout le monde.", true, Some(1500));
        log.record("on", false, Some(1900));
        log.record("un test", false, Some(2200));
        assert_eq!(log.text(), "Bonjour tout le monde. un test");
        assert_eq!(log.updates, 5);
        // "bon" -> "bonjour" extends the tail; "on" -> "un test" rewrites it.
        assert_eq!(log.tail_rewrites, 1);
        assert_eq!(log.curve(), "900:1,1100:1,1500:4,1900:5,2200:6");
    }

    #[test]
    fn agreement_counts_final_words_the_draft_had_in_order() {
        let mut log = PreviewLog::new();
        log.record("Bonjour tout le monde", true, None);
        assert_eq!(log.agreement_with("bonjour, tout le monde !"), Some(1.0));
        assert_eq!(log.agreement_with("Bonjour à tout le monde"), Some(0.8));
        assert_eq!(log.agreement_with("   "), None);
    }
}
