//! Commands backing the editable pre-paste preview window.

use tauri::{AppHandle, Emitter};
use tauri_plugin_clipboard_manager::ClipboardExt;

/// Copy the (possibly edited) text to the clipboard and close the preview.
/// The most reliable action: the user pastes it wherever they want.
#[tauri::command]
#[specta::specta]
pub fn preview_copy(app: AppHandle, text: String) -> Result<(), String> {
    app.clipboard()
        .write_text(text)
        .map_err(|e| format!("Failed to copy to clipboard: {}", e))?;
    crate::preview_panel::hide_preview(&app);
    Ok(())
}

/// Close the preview without inserting anything.
#[tauri::command]
#[specta::specta]
pub fn preview_cancel(app: AppHandle) {
    crate::preview_panel::hide_preview(&app);
}

/// Insert the (possibly edited) text into the previously active app.
///
/// The preview is a focusable window, so we hide it first to return focus to
/// the prior app, then paste after a short delay.
///
/// Paste is timing- and OS-dependent, so on failure we never silently drop the
/// text: we copy it to the clipboard (so ⌘V recovers it) and emit `paste-error`
/// to surface a toast — mirroring the auto-paste path's error signalling.
#[tauri::command]
#[specta::specta]
pub fn preview_paste(app: AppHandle, text: String) -> Result<(), String> {
    crate::preview_panel::hide_preview(&app);

    let app_clone = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(160));
        let paste_app = app_clone.clone();
        let fallback_text = text.clone();
        let result = app_clone.run_on_main_thread(move || {
            if let Err(e) = crate::utils::paste(text, paste_app.clone()) {
                log::error!("Preview paste failed: {}", e);
                // Preserve the text so the user can paste it manually, then
                // surface the failure via the shared paste-error toast.
                if let Err(ce) = paste_app.clipboard().write_text(fallback_text) {
                    log::error!("Failed to copy fallback text to clipboard: {}", ce);
                }
                let _ = paste_app.emit("paste-error", ());
            }
        });
        if let Err(e) = result {
            log::error!("Failed to run preview paste on main thread: {:?}", e);
        }
    });

    Ok(())
}
