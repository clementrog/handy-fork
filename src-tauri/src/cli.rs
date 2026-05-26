use clap::Parser;

#[derive(Parser, Debug, Clone, Default)]
#[command(name = "handy", about = "Handy - Speech to Text")]
pub struct CliArgs {
    /// Start with the main window hidden
    #[arg(long)]
    pub start_hidden: bool,

    /// Disable the system tray icon
    #[arg(long)]
    pub no_tray: bool,

    /// Toggle transcription on/off (sent to running instance)
    #[arg(long)]
    pub toggle_transcription: bool,

    /// Toggle transcription with post-processing on/off (sent to running instance)
    #[arg(long)]
    pub toggle_post_process: bool,

    /// Cancel the current operation (sent to running instance)
    #[arg(long)]
    pub cancel: bool,

    /// Override the selected post-process prompt id before --toggle-post-process.
    /// Persists the selection in settings (CLI flag is intentionally durable here so
    /// concurrent shortcuts can each route to their own prompt deterministically).
    #[arg(long)]
    pub prompt_id: Option<String>,

    /// Override the post-process model for the active provider before --toggle-post-process.
    /// Persists the selection in settings.
    #[arg(long)]
    pub model: Option<String>,

    /// Enable debug mode with verbose logging
    #[arg(long)]
    pub debug: bool,
}
