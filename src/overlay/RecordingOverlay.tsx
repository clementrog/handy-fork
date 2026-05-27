import { listen } from "@tauri-apps/api/event";
import React, { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  MicrophoneIcon,
  TranscriptionIcon,
  CancelIcon,
} from "../components/icons";
import "./RecordingOverlay.css";
import { commands } from "@/bindings";
import i18n, { syncLanguageFromSettings } from "@/i18n";
import { getLanguageDirection } from "@/lib/utils/rtl";

type OverlayState = "recording" | "transcribing" | "processing";
type OverlayPayload =
  | OverlayState
  | {
      state: OverlayState;
      modeLabel?: string;
      micName?: string;
      liveSubtitles?: boolean;
    };

// Partial/final draft-subtitle update emitted by the backend while recording.
type LiveSubtitlePayload = {
  text: string;
  isFinal: boolean;
};

// Derived recording sub-states surfaced to the user as trust signals.
type MicState = "starting" | "listening" | "hearing" | "silence" | "nosignal";

const BAR_COUNT = 12;

const MIC_STATE_KEY: Record<MicState, string> = {
  starting: "overlay.starting",
  listening: "overlay.listening",
  hearing: "overlay.hearing",
  silence: "overlay.silence",
  nosignal: "overlay.noSignal",
};

function formatTimer(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const minutes = Math.floor(total / 60);
  const seconds = total % 60;
  return `${minutes}:${String(seconds).padStart(2, "0")}`;
}

const RecordingOverlay: React.FC = () => {
  const { t } = useTranslation();
  const [isVisible, setIsVisible] = useState(false);
  const [state, setState] = useState<OverlayState>("recording");
  const [modeLabel, setModeLabel] = useState("Raw transcription");
  const [micName, setMicName] = useState("");
  const [levels, setLevels] = useState<number[]>(Array(BAR_COUNT).fill(0));
  const [micState, setMicState] = useState<MicState>("starting");
  const [elapsedMs, setElapsedMs] = useState(0);
  // Live draft subtitles: a temporary trust signal only. Never pasted, never
  // part of the final transcription.
  const [liveSubtitlesEnabled, setLiveSubtitlesEnabled] = useState(false);
  const [liveSubtitle, setLiveSubtitle] = useState("");

  const smoothedLevelsRef = useRef<number[]>(Array(BAR_COUNT).fill(0));
  // Adaptive peak: tracks the loudest recent energy and decays slowly, so the
  // meter self-calibrates to the user's voice/mic gain instead of relying on
  // an absolute scale (the old bars barely moved on quiet mics).
  const peakRef = useRef(0.0001);
  const everSpokeRef = useRef(false);
  const lastSpeechTsRef = useRef(0);
  const recordingStartTsRef = useRef(0);
  const direction = getLanguageDirection(i18n.language);

  const resetRecordingTrust = () => {
    recordingStartTsRef.current = Date.now();
    peakRef.current = 0.0001;
    everSpokeRef.current = false;
    lastSpeechTsRef.current = 0;
    smoothedLevelsRef.current = Array(BAR_COUNT).fill(0);
    setLevels(Array(BAR_COUNT).fill(0));
    setMicState("starting");
    setElapsedMs(0);
  };

  useEffect(() => {
    const setupEventListeners = async () => {
      // Listen for show-overlay event from Rust
      const unlistenShow = await listen("show-overlay", async (event) => {
        // Sync language from settings each time overlay is shown
        await syncLanguageFromSettings();
        const payload = event.payload as OverlayPayload;
        if (typeof payload === "string") {
          setState(payload);
          setModeLabel("Raw transcription");
          setMicName("");
          setLiveSubtitlesEnabled(false);
        } else {
          setState(payload.state);
          setModeLabel(payload.modeLabel || "Raw transcription");
          setMicName(payload.micName || "");
          setLiveSubtitlesEnabled(Boolean(payload.liveSubtitles));
        }
        if (
          (typeof payload === "string" ? payload : payload.state) ===
          "recording"
        ) {
          resetRecordingTrust();
          // Clear any stale draft text from a previous recording.
          setLiveSubtitle("");
        }
        setIsVisible(true);
      });

      // Listen for hide-overlay event from Rust
      const unlistenHide = await listen("hide-overlay", () => {
        setIsVisible(false);
        // Drop the draft subtitle as soon as recording stops or the preview opens.
        setLiveSubtitle("");
      });

      // Listen for live draft-subtitle updates (partial guesses while recording)
      const unlistenSubtitle = await listen<LiveSubtitlePayload>(
        "live-subtitle",
        (event) => {
          setLiveSubtitle(event.payload.text);
        },
      );

      // Listen for mic-level updates (vocal-band spectrum buckets from Rust)
      const unlistenLevel = await listen<number[]>("mic-level", (event) => {
        const newLevels = event.payload as number[];

        // Smooth per-bar to reduce jitter
        const smoothed = smoothedLevelsRef.current.map((prev, i) => {
          const target = newLevels[i] || 0;
          return prev * 0.6 + target * 0.4;
        });
        smoothedLevelsRef.current = smoothed;

        const energy = Math.max(...smoothed, 0);
        // Track an adaptive peak that decays so the meter always uses its full
        // range, then normalize the bars against it.
        peakRef.current = Math.max(energy, peakRef.current * 0.99);
        const peak = Math.max(peakRef.current, 0.02);
        setLevels(
          smoothed.slice(0, BAR_COUNT).map((v) => Math.min(1, v / peak)),
        );

        // Speech vs silence, relative to the adaptive peak plus an absolute
        // floor (so a dead mic never reads as speech).
        if (energy > 0.02 && energy / peak > 0.22) {
          everSpokeRef.current = true;
          lastSpeechTsRef.current = Date.now();
        }
      });

      // Cleanup function
      return () => {
        unlistenShow();
        unlistenHide();
        unlistenLevel();
        unlistenSubtitle();
      };
    };

    setupEventListeners();
  }, []);

  // Tick the timer + derive the mic state while recording.
  useEffect(() => {
    if (!isVisible || state !== "recording") {
      return;
    }
    const tick = () => {
      const now = Date.now();
      const elapsed = now - recordingStartTsRef.current;
      setElapsedMs(elapsed);

      let next: MicState;
      if (elapsed < 350) {
        next = "starting";
      } else if (peakRef.current < 0.012 && elapsed > 2200) {
        next = "nosignal";
      } else if (now - lastSpeechTsRef.current < 400) {
        next = "hearing";
      } else if (everSpokeRef.current) {
        next = "silence";
      } else {
        next = "listening";
      }
      setMicState(next);
    };
    tick();
    const id = setInterval(tick, 150);
    return () => clearInterval(id);
  }, [isVisible, state]);

  const getIcon = () => {
    if (state === "recording") {
      return <MicrophoneIcon />;
    } else {
      return <TranscriptionIcon />;
    }
  };

  return (
    <div
      dir={direction}
      className={`recording-overlay ${isVisible ? "fade-in" : ""} ${
        liveSubtitlesEnabled ? "has-live-subtitles" : ""
      }`}
    >
      <div className="overlay-left">{getIcon()}</div>

      <div className="overlay-middle">
        <div className="mode-label">{modeLabel}</div>
        {state === "recording" && (
          <>
            <div className="status-row">
              <span className={`status-dot ${micState}`} />
              <span className="rec-timer">{formatTimer(elapsedMs)}</span>
              <div className={`bars-container ${micState}`}>
                {levels.map((v, i) => (
                  <div
                    key={i}
                    className="bar"
                    style={{
                      height: `${3 + v * 15}px`,
                      opacity: Math.max(0.25, v),
                    }}
                  />
                ))}
              </div>
            </div>
            {/* When live subtitles are active the draft text becomes the
                primary trust signal, so we drop the state/mic-name row to free
                vertical room (state is still conveyed by the dot + meter). */}
            {!liveSubtitlesEnabled && (
              <div className="status-meta">
                <span className="status-word">
                  {t(MIC_STATE_KEY[micState])}
                </span>
                {micName && <span className="mic-name">{micName}</span>}
              </div>
            )}
            {liveSubtitlesEnabled && (
              // Fixed-height draft band: rendered even when empty so incoming
              // text never resizes or shifts the overlay. Draft/temporary only.
              <div className="live-subtitle" aria-hidden={!liveSubtitle}>
                {liveSubtitle}
              </div>
            )}
          </>
        )}
        {state === "transcribing" && (
          <div className="transcribing-text">{t("overlay.transcribing")}</div>
        )}
        {state === "processing" && (
          <div className="transcribing-text">{t("overlay.rewriting")}</div>
        )}
      </div>

      <div className="overlay-right">
        {state === "recording" && (
          <div
            className="cancel-button"
            onClick={() => {
              commands.cancelOperation();
            }}
          >
            <CancelIcon />
          </div>
        )}
      </div>
    </div>
  );
};

export default RecordingOverlay;
