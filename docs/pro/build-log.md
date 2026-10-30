# Build log: local unsigned release build, 2026-09-15

Goal: run `bun install` then the BUILD.md build command with a 25-minute cap, unsigned, and record what happened. No certificate was used. Nothing was published. No source file was changed; the build wrote only to `src-tauri/target/` and `dist/`.

## Machine and repo

| Item | Value |
|---|---|
| Machine | Apple M5 Max, 128 GB, macOS 26.5.1 (25F80), arm64 |
| Xcode | 26.6 (17F113), macOS SDK 26.5, Swift 6.3.3 |
| bun | 1.3.13 |
| cargo / rustc | 1.95.0 (Homebrew, no rustup) |
| cmake | 4.3.2 |
| Repo | `/Users/clement/projects/handy-fork`, branch `main` at a757bfa, clean tree before and after the build (`target/` and `dist/` are ignored); the only untracked entry afterwards is `docs/`, these notes |
| Cache | `src-tauri/target/` was 15 GB before the run, warm from a May 28 release build and Sep 2 debug builds. Compile times below are warm, not cold. |
| node_modules | present since Sep 1 |

## Commands, in order

Environment for every command: `HANDY_NO_APPLE_INTELLIGENCE=1` (forces the Apple Intelligence Swift stub, the proven local setting from the fork notes) and `CMAKE_POLICY_VERSION_MINIMUM=3.5` (cmake 4 refuses whisper.cpp's old policy floor). Every `APPLE_*` and `TAURI_SIGNING*` variable was unset explicitly; none was set to begin with. The commands ran from a small Python runner in the session scratchpad that killed the process group at 25 minutes; the cap was never reached.

### 1. `bun install`

Result: exit 0 in 0.2 s. "Checked 353 installs across 427 packages (no changes)". The `postinstall` hook `scripts/check-nix-deps.ts` ran clean.

### 2. `bun run tauri build` (the BUILD.md command)

Result: exit 1 after 177.1 s, but the bundles were produced first.

- `beforeBuildCommand` ran `tsc && vite build`: 2123 modules, main chunk 488 kB, plus the overlay and preview entry points.
- Cargo: `Finished release profile [optimized] target(s) in 2m 31s`. One Rust warning: `unused_assignments` on `model_takes_initial_prompt` at line 1232 of `src-tauri/src/managers/transcription.rs`. No `cargo:warning` about Swift stubs, so the live-subtitle bridge compiled against the real SDK 26 API (SDK 26.5 is above the `sdk_major >= 26` gate in `src-tauri/build.rs`).
- Bundling: `Handy.app` signed with identity `"-"` (ad-hoc), then "skipping app notarization, no APPLE_ID & APPLE_PASSWORD & APPLE_TEAM_ID or APPLE_API_KEY & APPLE_API_ISSUER & APPLE_API_KEY_PATH environment variables found", then `Handy_0.9.6_aarch64.dmg`, then the updater archive `Handy.app.tar.gz`.
- Then the exact error:

```text
A public key has been found, but no private key. Make sure to set `TAURI_SIGNING_PRIVATE_KEY` environment variable.
       Error A public key has been found, but no private key. Make sure to set `TAURI_SIGNING_PRIVATE_KEY` environment variable.
error: script "tauri" exited with code 1
```

Cause: `src-tauri/tauri.conf.json` has `bundle.createUpdaterArtifacts: true` and `plugins.updater.pubkey` (cjpais's key). The CLI signs the updater archive at the end and needs the matching private key, which this machine does not have and should not have.

### 3. Retry: `bun run tauri build --config '{"bundle":{"createUpdaterArtifacts":false}}'`

A command-line override, not a file change. Result: exit 0 after 145.7 s. Cargo reported the build up to date, so the time went to the frontend build, ad-hoc signing and the DMG script.

Total wall time for the three steps: 323 s (5 min 23 s), started 15:17:48, finished 15:23:11.

## Outputs

| Path | Size | Notes |
|---|---|---|
| `/Users/clement/projects/handy-fork/src-tauri/target/release/bundle/dmg/Handy_0.9.6_aarch64.dmg` | 19,429,448 bytes (19.4 MB) | from the retry, 15:23 |
| `/Users/clement/projects/handy-fork/src-tauri/target/release/bundle/macos/Handy.app` | 41.4 MB on disk | single Mach-O `Contents/MacOS/handy`, 40,782,560 bytes, arm64 only; no `Frameworks/` folder; resources under `Contents/Resources/resources/` |
| `/Users/clement/projects/handy-fork/src-tauri/target/release/bundle/macos/Handy.app.tar.gz` | 19 MB | leftover updater archive from step 2, no `.sig` next to it |

Bundle check (`codesign -dv --entitlements - --xml`): `Identifier=com.pais.handy`, `Signature=adhoc`, flags `adhoc,runtime`, `TeamIdentifier=not set`, entitlements `com.apple.security.device.audio-input` and `device.microphone` present. `Info.plist`: `CFBundleName=Handy`, version 0.9.6, `LSMinimumSystemVersion=10.15`, `NSSpeechRecognitionUsageDescription` present.

Not done: launching the app, granting permissions, or a runtime test of the two modes and the subtitles. Not needed for this log; see the smoke test in `build-runbook.md`.

## What this tells the runbook

- The toolchain on this Mac builds the fork end to end in minutes when the cache is warm. A cold build will take longer; upstream CI rebuilds from scratch on each release and does not publish timings.
- The updater config must change before any release build: disable `createUpdaterArtifacts` or provide your own key pair (see `build-runbook.md`, section 2).
- Everything in the bundle still says Handy: name, identifier, icon. The rename is not optional (see `licence.md`).
- Full Xcode is present, so a release build can drop `HANDY_NO_APPLE_INTELLIGENCE=1` and include the Apple Intelligence bridge. Not tested today.
