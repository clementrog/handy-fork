//! Editable pre-paste preview window.
//!
//! For long/structured rewrites the user wants to review and edit the text
//! before it lands in another app (Claude Code, Slack, …) instead of it being
//! auto-pasted blind. Unlike the recording overlay (a non-activating NSPanel),
//! this is a normal focusable window so the textarea can be edited.
//!
//! Lifecycle: [`show_preview`] opens exactly one pending [`PreviewSession`]
//! and hands its token to the webview with the payload. Paste/copy/cancel must
//! echo that token back to [`resolve_preview`], which releases the pipeline
//! once — a double ⌘↵ or a click racing a key can't paste twice or emit two
//! `ProcessingFinished` events. The webview pulls the pending payload on mount
//! (`preview_pending`), so an emit that raced the page load is not lost.

use serde::Serialize;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

// Window is transparent; the glass panel sits inside with a margin so its soft
// CSS shadow has room to bleed. Hence slightly larger than the visible panel.
const PREVIEW_WIDTH: f64 = 600.0;
const PREVIEW_HEIGHT: f64 = 440.0;

/// Are we currently executing on the AppKit main thread?
#[cfg(target_os = "macos")]
fn on_main_thread() -> bool {
    objc2::MainThreadMarker::new().is_some()
}

/// Run `f` on the main thread and return its result.
///
/// AppKit (`NSWorkspace`, `NSRunningApplication`) must be touched from the main
/// thread. Callers here run on worker threads (the async transcription pipeline
/// for show, command handlers for hide), so by default we hop to the main
/// thread and wait briefly for the result. If we are *already* on the main
/// thread we run inline — dispatching-and-waiting there would deadlock, so this
/// fast path makes the helper safe regardless of caller thread.
#[cfg(target_os = "macos")]
fn run_on_main_sync<T, F>(app_handle: &AppHandle, f: F) -> Option<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    if on_main_thread() {
        return Some(f());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    if app_handle
        .run_on_main_thread(move || {
            let _ = tx.send(f());
        })
        .is_err()
    {
        return None;
    }
    rx.recv_timeout(std::time::Duration::from_millis(500)).ok()
}

/// Capture the frontmost-app PID on the main thread (see [`run_on_main_sync`]).
fn capture_frontmost_pid_main(app_handle: &AppHandle) -> Option<i32> {
    #[cfg(target_os = "macos")]
    {
        run_on_main_sync(app_handle, crate::preview_focus::capture_frontmost_pid).flatten()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app_handle;
        crate::preview_focus::capture_frontmost_pid()
    }
}

/// Activate the app with the given PID on the main thread (best-effort).
fn activate_pid_main(app_handle: &AppHandle, pid: i32) {
    #[cfg(target_os = "macos")]
    {
        let _ = run_on_main_sync(app_handle, move || {
            crate::preview_focus::activate_pid(pid);
        });
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app_handle, pid);
    }
}

/// What the preview webview shows. `token` identifies this particular preview
/// and must be echoed back by the resolving command.
#[derive(Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PreviewPayload {
    pub token: u32,
    pub final_text: String,
    pub raw_transcript: String,
    pub mode_label: String,
}

/// The single preview that may be pending at a time (managed Tauri state).
#[derive(Default)]
pub struct PreviewSession {
    pending: Mutex<Option<PreviewPayload>>,
    next_token: AtomicU32,
}

impl PreviewSession {
    /// Register `payload` as the pending preview, stamping a fresh token.
    /// Any previously pending preview becomes stale.
    fn open(&self, mut payload: PreviewPayload) -> Option<PreviewPayload> {
        // Tokens start at 1 so the webview's initial 0 never matches.
        payload.token = self
            .next_token
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1);
        *self.pending.lock().ok()? = Some(payload.clone());
        Some(payload)
    }

    /// Take the pending preview if `token` matches it. False for a stale,
    /// duplicate or unknown token — the caller must then do nothing.
    fn resolve(&self, token: u32) -> bool {
        let Ok(mut pending) = self.pending.lock() else {
            return false;
        };
        match pending.as_ref() {
            Some(p) if p.token == token => {
                *pending = None;
                true
            }
            _ => false,
        }
    }

    /// The pending preview, if any (for the webview's ready handshake).
    pub fn pending(&self) -> Option<PreviewPayload> {
        self.pending.lock().ok()?.clone()
    }
}

/// Create the preview window once at startup, hidden, so its `show-preview`
/// event listener is registered before we ever emit to it.
pub fn create_preview_panel(app_handle: &AppHandle) {
    if app_handle.get_webview_window("preview_panel").is_some() {
        return;
    }

    let mut builder = WebviewWindowBuilder::new(
        app_handle,
        "preview_panel",
        WebviewUrl::App("src/preview/index.html".into()),
    )
    .title("Review transcription")
    // Borderless transparent window: the frontend draws its own rounded glass
    // panel (blur/shadow/border), so we drop all native chrome — no title bar,
    // no traffic lights. Transparency relies on `macOSPrivateApi` (already
    // enabled in tauri.conf.json) and mirrors the recording overlay's setup.
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .inner_size(PREVIEW_WIDTH, PREVIEW_HEIGHT)
    .min_inner_size(420.0, 280.0)
    .resizable(true)
    .maximizable(false)
    // Non-closable so the macOS red button can't destroy the window and lose
    // the registered `show-preview` listener; dismissal is via Cancel/Esc,
    // which only hides it. (The global CloseRequested handler also prevents
    // close, but disabling the button avoids that path's dock-policy side
    // effect.)
    .closable(false)
    .always_on_top(true)
    .center()
    .visible(false);

    if let Some(data_dir) = crate::portable::data_dir() {
        builder = builder.data_directory(data_dir.join("webview"));
    }

    if let Err(e) = builder.build() {
        log::error!("Failed to create preview panel window: {}", e);
    }
}

/// Show the preview window and hand it the text to review.
///
/// Returns `true` if the preview is pending: the window was shown and the
/// payload delivered (by event, or pulled by the webview once it mounts). The
/// caller uses this to decide whether to keep the transcription coordinator
/// busy (preview pending) or let it return to idle (preview unavailable).
pub fn show_preview(
    app_handle: &AppHandle,
    final_text: String,
    raw_transcript: String,
    mode_label: String,
) -> bool {
    if app_handle.get_webview_window("preview_panel").is_none() {
        create_preview_panel(app_handle);
    }

    // Record the app the user was dictating into, before showing the preview
    // steals focus, so paste/cancel can return focus to it. Capture here (not
    // at window creation) because the target app is frontmost at this point —
    // the overlay is non-activating and Handy itself runs in the tray.
    if let Some(state) = app_handle.try_state::<crate::preview_focus::PreviewFocus>() {
        let pid = capture_frontmost_pid_main(app_handle);
        if let Ok(mut guard) = state.0.lock() {
            *guard = pid;
        }
    }

    let Some(session) = app_handle.try_state::<PreviewSession>() else {
        log::error!("PreviewSession state missing; cannot show preview");
        return false;
    };
    let Some(payload) = session.open(PreviewPayload {
        token: 0,
        final_text,
        raw_transcript,
        mode_label,
    }) else {
        log::error!("PreviewSession lock poisoned; cannot show preview");
        return false;
    };

    let Some(window) = app_handle.get_webview_window("preview_panel") else {
        log::error!("Preview window unavailable; cannot show preview");
        session.resolve(payload.token);
        return false;
    };
    // The emit is best-effort: a webview that is still loading pulls the
    // pending payload via `preview_pending` when it mounts. Failing to make the
    // window visible is fatal — nobody could resolve an invisible preview — so
    // that path releases the session and lets the caller fall back to the
    // clipboard instead of wedging the coordinator.
    if let Err(e) = window.emit("show-preview", payload.clone()) {
        log::warn!(
            "Failed to emit show-preview payload (webview will pull it): {}",
            e
        );
    }
    if let Err(e) = window.show() {
        log::error!("Failed to show preview window: {}", e);
        session.resolve(payload.token);
        return false;
    }
    if let Err(e) = window.set_focus() {
        log::error!("Failed to focus preview window: {}", e);
    }
    true
}

/// Resolve the pending preview identified by `token`: hide the window, hand
/// focus back to the app the user was dictating into, and release the
/// transcription pipeline that [`show_preview`] kept busy. Exactly one call per
/// preview succeeds; a stale or duplicate token returns `false` and does
/// nothing, so callers must skip their side effects (paste, copy) in that case.
pub fn resolve_preview(app_handle: &AppHandle, token: u32) -> bool {
    let resolved = app_handle
        .try_state::<PreviewSession>()
        .map(|s| s.resolve(token))
        .unwrap_or(false);
    if !resolved {
        log::debug!("Ignoring preview command with stale or duplicate token {token}");
        return false;
    }
    if let Some(window) = app_handle.get_webview_window("preview_panel") {
        let _ = window.hide();
    }
    // Return key focus to the app that was frontmost before the preview opened,
    // so a follow-up paste lands there (and dismissal leaves the user back in
    // their app). Single-use: `take()` clears it for the next preview.
    if let Some(state) = app_handle.try_state::<crate::preview_focus::PreviewFocus>() {
        if let Some(pid) = state.0.lock().ok().and_then(|mut g| g.take()) {
            // AppKit activation must run on the main thread; best-effort.
            activate_pid_main(app_handle, pid);
        }
    }
    if let Some(c) = app_handle.try_state::<crate::TranscriptionCoordinator>() {
        c.notify_processing_finished();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload() -> PreviewPayload {
        PreviewPayload {
            token: 0,
            final_text: "final".into(),
            raw_transcript: "raw".into(),
            mode_label: "mode".into(),
        }
    }

    #[test]
    fn preview_resolves_exactly_once() {
        let s = PreviewSession::default();
        let p = s.open(payload()).expect("open");
        assert_eq!(s.pending().map(|p| p.token), Some(p.token));
        assert!(s.resolve(p.token));
        assert!(!s.resolve(p.token), "a duplicate command must be ignored");
        assert!(s.pending().is_none());
    }

    #[test]
    fn stale_token_cannot_resolve_a_newer_preview() {
        let s = PreviewSession::default();
        let old = s.open(payload()).expect("open");
        let new = s.open(payload()).expect("open");
        assert_ne!(old.token, new.token);
        assert!(!s.resolve(old.token));
        assert!(s.resolve(new.token));
    }

    #[test]
    fn unknown_token_never_resolves() {
        let s = PreviewSession::default();
        assert!(!s.resolve(0));
        assert!(!s.resolve(1));
    }
}
