//! One `[timing]` log line per dictation: where the time went between the
//! trigger and the paste.
//!
//! Every mark is the number of milliseconds since the dictation was triggered,
//! so the spans the user feels (trigger to overlay, overlay to live capture,
//! stop to paste) are plain subtractions. The line carries no transcript text.

use log::info;
use std::sync::{Mutex, MutexGuard};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

struct Trace {
    started: Instant,
    /// Wall clock at the trigger, to line the trace up with timestamps taken
    /// outside the app (the hotkey press in Hammerspoon).
    epoch_ms: u128,
    marks: Vec<(&'static str, u128)>,
    notes: Vec<(&'static str, String)>,
    /// Set once the result is handed to the main thread for pasting: from then
    /// on the paste closure, not the pipeline's drop guard, ends the trace.
    pasting: bool,
}

static TRACE: Mutex<Option<Trace>> = Mutex::new(None);

fn trace() -> MutexGuard<'static, Option<Trace>> {
    TRACE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn log_line(trace: &Trace, outcome: &str) {
    let marks: Vec<String> = trace
        .marks
        .iter()
        .map(|(name, ms)| format!("{name}={ms}"))
        .collect();
    let notes: Vec<String> = trace
        .notes
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    info!(
        "[timing] outcome={} epoch_ms={} | {} | {}",
        outcome,
        trace.epoch_ms,
        marks.join(" "),
        notes.join(" ")
    );
}

/// Start the trace for a new dictation. A trace still open from the previous
/// one (a preview left unresolved, say) is logged first so it is never lost.
pub fn begin() {
    let mut guard = trace();
    if let Some(previous) = guard.take() {
        log_line(&previous, "superseded");
    }
    *guard = Some(Trace {
        started: Instant::now(),
        epoch_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0),
        marks: Vec::new(),
        notes: Vec::new(),
        pasting: false,
    });
}

/// Record a moment. Only the first occurrence of a name counts, so a mark can
/// sit on a path that runs many times per dictation (every voiced frame, every
/// preview update).
pub fn mark(name: &'static str) {
    if let Some(trace) = trace().as_mut() {
        if trace.marks.iter().all(|(existing, _)| *existing != name) {
            let ms = trace.started.elapsed().as_millis();
            trace.marks.push((name, ms));
        }
    }
}

/// Record a moment that recurs, keeping the latest occurrence.
pub fn mark_latest(name: &'static str) {
    if let Some(trace) = trace().as_mut() {
        let ms = trace.started.elapsed().as_millis();
        match trace
            .marks
            .iter_mut()
            .find(|(existing, _)| *existing == name)
        {
            Some(entry) => entry.1 = ms,
            None => trace.marks.push((name, ms)),
        }
    }
}

/// Milliseconds since the trigger, when a dictation is being traced.
pub fn elapsed_ms() -> Option<u128> {
    trace()
        .as_ref()
        .map(|trace| trace.started.elapsed().as_millis())
}

/// Attach a fact about this dictation (mode, device, counts). Later values for
/// the same key replace earlier ones.
pub fn note(key: &'static str, value: impl ToString) {
    if let Some(trace) = trace().as_mut() {
        let value = value.to_string().replace(' ', "_");
        match trace
            .notes
            .iter_mut()
            .find(|(existing, _)| *existing == key)
        {
            Some(entry) => entry.1 = value,
            None => trace.notes.push((key, value)),
        }
    }
}

/// The result is on its way to the main thread for pasting.
pub fn pasting() {
    if let Some(trace) = trace().as_mut() {
        trace.pasting = true;
    }
}

/// Log the line and close the trace.
pub fn finish(outcome: &str) {
    if let Some(trace) = trace().take() {
        log_line(&trace, outcome);
    }
}

/// Close the trace when the pipeline ends without reaching a paste. A paste in
/// flight closes it itself, after the keystroke.
pub fn finish_unless_pasting(outcome: &str) {
    let mut guard = trace();
    if guard.as_ref().is_some_and(|trace| !trace.pasting) {
        if let Some(trace) = guard.take() {
            log_line(&trace, outcome);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The trace is one process-wide slot, so the cases run in a single test.
    #[test]
    fn a_trace_keeps_first_marks_latest_notes_and_closes_once() {
        begin();
        mark("stop");
        mark("stop");
        note("mode", "raw");
        note("mode", "post process");
        {
            let guard = trace();
            let open = guard.as_ref().expect("trace is open");
            // Other tests drive code that marks into the same slot, so only
            // this test's own names are checked.
            assert_eq!(open.marks.iter().filter(|(n, _)| *n == "stop").count(), 1);
            let mode: Vec<_> = open.notes.iter().filter(|(k, _)| *k == "mode").collect();
            assert_eq!(mode, vec![&("mode", "post_process".to_string())]);
        }

        pasting();
        finish_unless_pasting("ended");
        assert!(trace().is_some(), "a paste in flight keeps the trace open");

        finish("pasted");
        assert!(trace().is_none());

        // Nothing is open: marks and notes are dropped, never panic.
        mark("late");
        note("late", 1);
        finish("again");
        assert!(trace().is_none());
    }
}
