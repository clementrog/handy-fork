//! Editable pre-paste preview window.
//!
//! For long/structured rewrites (Mode 2) the user wants to review and edit the
//! text before it lands in another app (Claude Code, Slack, …) instead of it
//! being auto-pasted blind. Unlike the recording overlay (a non-activating
//! NSPanel), this is a normal focusable window so the textarea can be edited.

use serde::Serialize;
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

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PreviewPayload {
    final_text: String,
    raw_transcript: String,
    mode_label: String,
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
/// Returns `true` if the window was found/shown and the payload emitted. The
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

    if let Some(window) = app_handle.get_webview_window("preview_panel") {
        let payload = PreviewPayload {
            final_text,
            raw_transcript,
            mode_label,
        };
        // Both delivering the payload (`emit`) and making the window visible
        // (`show`) are required for the user to actually resolve the preview, so
        // either failing returns `false` — the caller then keeps the text safe
        // via the clipboard + paste-error fallback instead of wedging the
        // coordinator on an invisible/empty preview. `set_focus` only affects
        // ergonomics, so it stays non-fatal.
        if let Err(e) = window.emit("show-preview", payload) {
            log::error!("Failed to emit show-preview payload: {}", e);
            return false;
        }
        if let Err(e) = window.show() {
            log::error!("Failed to show preview window: {}", e);
            return false;
        }
        if let Err(e) = window.set_focus() {
            log::error!("Failed to focus preview window: {}", e);
        }
        true
    } else {
        log::error!("Preview window unavailable; cannot show preview");
        false
    }
}

/// Hide the preview window (used after paste/copy/cancel) and release the
/// transcription pipeline back to idle. Resolving the preview is what ends the
/// pipeline that [`show_preview`] kept busy, so this is where we notify the
/// coordinator. The call is idempotent — if the pipeline was already idle,
/// `ProcessingFinished` just re-asserts `Idle`.
pub fn hide_preview(app_handle: &AppHandle) {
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
}
