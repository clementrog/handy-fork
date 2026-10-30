# Build runbook: signed, notarised DMG and Polar delivery

Written 2026-09-15. `[NAME]` stands for the product name chosen in `licence.md`. Nothing in this runbook was executed with a certificate; the only build run today was unsigned (see `build-log.md`).

`docs/pro/` is outside the app bundle: `bundle.resources` in `src-tauri/tauri.conf.json` is `resources/**/*` relative to `src-tauri/`, and the frontend build reads `src/` only.

## 0. Facts about this machine (verified 2026-09-15)

| Item | State |
|---|---|
| macOS | 26.5.1 (25F80), Apple Silicon |
| Xcode | 26.6 (17F113), macOS SDK 26.5, Swift 6.3.3. `xcode-select -p` points at Xcode, not the CLT. |
| notarytool | `/Applications/Xcode.app/Contents/Developer/usr/bin/notarytool` via `xcrun` |
| bun | 1.3.13 |
| Rust | cargo and rustc 1.95.0 from Homebrew. No `rustup`, so no extra targets. |
| cmake | 4.3.2. Needs `CMAKE_POLICY_VERSION_MINIMUM=3.5` for whisper.cpp. |
| Signing identities | "Developer ID Application: Clément Rog (SGSC4994GZ)" is in the keychain, listed twice. "Handy Local Codesign" (self-signed, dev only) also present. |
| Updater key | No `TAURI_SIGNING_PRIVATE_KEY` in the environment or in `~/.zshrc`, `~/.zshenv`, `~/.zprofile`. No `~/.tauri/`. |
| Apple ID env | No `APPLE_*` variables set. |

## 1. Decision: architecture

Recommendation: ship Apple Silicon only. Reasons:

- A universal binary needs `rustup` with both `aarch64-apple-darwin` and `x86_64-apple-darwin` installed, then `bun run tauri build --target universal-apple-darwin`. Homebrew's Rust cannot add targets. Installing rustup means replacing the Homebrew Rust, which is a system-level tooling change. Your call, not done here.
- The Intel half also needs ONNX Runtime from Homebrew with `ORT_LIB_LOCATION` and `ORT_PREFER_DYNAMIC_LINK=1` (BUILD.md, "Intel Mac").
- Live subtitles are compiled only for `aarch64` (`src-tauri/src/live_transcription.rs`). An Intel buyer would not get the headline feature.
- MLX, the only fast local LLM path, is Apple Silicon only.

So the product is one `.dmg` built for `aarch64-apple-darwin`. The listing says so.

## 2. One-time source changes before a sellable build

Not done here (docs only). Each is a small edit:

1. `src-tauri/tauri.conf.json`: `productName` to `[NAME]`, `identifier` to `dev.clementrog.[name]`, `version` to `1.0.0`, `bundle.macOS.minimumSystemVersion` to `14.0` (the Swift bridges are availability-guarded, so a lower minimum is safe at runtime).
2. Icons: `bun run tauri icon path/to/[name]-1024.png` regenerates `src-tauri/icons/`. Redraw `src-tauri/resources/tray_*.png`, `handy.png`, `handy_warning.png`, `recording.png`, `transcribing.png`.
3. Updater, pick one:
   - Disable: set `bundle.createUpdaterArtifacts` to `false`, remove `plugins.updater`, set the default of `update_checks_enabled` to `false` in `src-tauri/src/settings.rs`. Customers re-download from Polar. Recommended for v1.
   - Own it: `bun run tauri signer generate -w ~/.tauri/[name].key` prints a public key. Put it in `plugins.updater.pubkey` and set `endpoints` to `https://github.com/clementrog/handy-fork/releases/latest/download/latest.json` (the fork is public, so GitHub Releases can host `latest.json`, the `.app.tar.gz` and its `.sig`). Build with `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` set. Never ship the current config: the cjpais public key plus the cjpais endpoint means the Pro app would accept upstream Handy as an update and overwrite itself.
4. Prompts: Pack 0 and Pack 1 into `default_post_process_prompts()` (see `feature-gap.md`).
5. Licence files: `LICENSE-Handy.txt` and `NOTICE.txt` in `src-tauri/resources/` (see `licence.md`).
6. In-app mode hotkeys: section 6 below.
7. Live subtitles switch: replace the `experimental_enabled` gate with a dedicated setting.

## 3. Build, sign, notarise

Run from a clean shell. Tauri signs the .app with `APPLE_SIGNING_IDENTITY`, notarises it when the Apple ID or API-key variables are present, staples the ticket to the .app, then builds and signs the DMG. The env var names below are the ones today's build log printed when it skipped notarisation.

```bash
cd /Users/clement/projects/handy-fork
bun install

# Pick the identity by hash: the name is listed twice in the keychain.
security find-identity -v -p codesigning | grep "Developer ID Application"
export APPLE_SIGNING_IDENTITY="<40-hex hash of the Developer ID Application cert>"

# Notarisation credentials, option A: Apple ID + app-specific password.
export APPLE_ID="<apple id email>"
export APPLE_PASSWORD="<app-specific password from appleid.apple.com>"
export APPLE_TEAM_ID="SGSC4994GZ"
# Option B, better for repeat builds: App Store Connect API key.
# export APPLE_API_KEY="<key id>" APPLE_API_ISSUER="<issuer uuid>" APPLE_API_KEY_PATH="$HOME/.private_keys/AuthKey_<key id>.p8"

# Updater key, only if the updater is kept (section 2, item 3).
# export TAURI_SIGNING_PRIVATE_KEY="$HOME/.tauri/[name].key" TAURI_SIGNING_PRIVATE_KEY_PASSWORD="<password>"

CMAKE_POLICY_VERSION_MINIMUM=3.5 \
bun run tauri build --target aarch64-apple-darwin \
  --config '{"bundle":{"macOS":{"signingIdentity":"'"$APPLE_SIGNING_IDENTITY"'"}}}'
```

Notes:

- The `--config` override is belt and braces. Upstream CI leaves `signingIdentity: "-"` in the file and relies on `APPLE_SIGNING_IDENTITY` (`.github/workflows/build.yml`, line 524). The override makes the intent visible in the shell history.
- Leave `HANDY_NO_APPLE_INTELLIGENCE` unset for the sellable build: with full Xcode the real Apple Intelligence bridge compiles, which gives a zero-download fallback provider. Set `HANDY_NO_APPLE_INTELLIGENCE=1` only if `build.rs` fails on `FoundationModelsMacros`.
- With `--target`, output lands in `src-tauri/target/aarch64-apple-darwin/release/bundle/`. Without it, in `src-tauri/target/release/bundle/`.
- Hardened runtime and the entitlements file are already configured (`bundle.macOS.hardenedRuntime: true`, `Entitlements.plist` with `com.apple.security.device.audio-input` and `device.microphone`). Both are required for notarisation and for the microphone to work under hardened runtime.
- Expect 15 to 25 minutes for a cold build plus 2 to 10 minutes for the notary service.

### Verify the .app

```bash
APP=src-tauri/target/aarch64-apple-darwin/release/bundle/macos/[NAME].app
codesign -dvv --strict "$APP"                       # Authority=Developer ID Application, TeamIdentifier=SGSC4994GZ
codesign -d --entitlements - --xml "$APP" | grep audio-input
spctl -a -vv -t exec "$APP"                          # source=Notarized Developer ID
xcrun stapler validate "$APP"                        # The validate action worked
```

### Notarise and staple the DMG too

Tauri signs the DMG but does not submit it (tauri-cli 2.11 behaviour: today's log shows one notarisation line, for the .app, and none for the DMG). A stapled .app inside is enough for Gatekeeper, but stapling the DMG avoids a network check on first open and covers the case where the user launches straight from the mounted image.

```bash
DMG=src-tauri/target/aarch64-apple-darwin/release/bundle/dmg/[NAME]_1.0.0_aarch64.dmg
xcrun notarytool store-credentials "[name]-notary" --apple-id "$APPLE_ID" --team-id SGSC4994GZ --password "$APPLE_PASSWORD"   # once
xcrun notarytool submit "$DMG" --keychain-profile "[name]-notary" --wait
xcrun stapler staple "$DMG"
spctl -a -vv -t open --context context:primary-signature "$DMG"   # source=Notarized Developer ID
shasum -a 256 "$DMG"                                              # publish this hash on the listing
```

If `notarytool` reports "Invalid", run `xcrun notarytool log <submission id> --keychain-profile "[name]-notary"` and read the JSON. The usual causes are a missing hardened runtime on a nested binary or an unsigned dylib. Today's bundle has no `Frameworks/` folder and a single Mach-O, so the risk is low.

### Smoke test

On a second Mac or a fresh macOS user account: download the DMG from the Polar link, open it, drag to Applications, launch. Expected: the standard "downloaded from the internet" dialog with no "unidentified developer" warning. Grant Microphone and Accessibility. Quit, relaunch, record: the grants must persist. They do with a Developer ID signature because the designated requirement is stable across rebuilds. `scripts/setup-local-signing.sh` is for local ad-hoc builds only and is not part of the release.

## 4. Release hygiene

- Tag the commit: `git tag [name]-v1.0.0`. Keep the built DMG and its sha256 in a `releases/` folder outside the repo.
- File name: `[NAME]-1.0.0-apple-silicon.dmg`. Customers understand that faster than `aarch64`.
- Release notes in the Polar product description and in a `CHANGELOG-pro.md` under `docs/pro/`.

## 5. Polar delivery

Facts (Polar docs, checked 2026-09-15): file downloads up to 10 GB per file; licence keys are an optional benefit with prefixes, activation limits and expiry; the free Starter plan charges 5% + 50 cents per transaction; Polar is the merchant of record and handles VAT.

Steps:

1. Create the organisation (or reuse the one used for the Framer components) and a product: type "one-time purchase", price from `listing.md`, currency USD.
2. Benefit "File Downloads": upload the stapled DMG. Add a second file with the Pack 1 JSON and the setup guide PDF if they are not baked into the app.
3. Benefit "Custom" (text shown after purchase): install steps, the LM Studio or mlx-lm setup link, the sha256, the support email.
4. Benefit "License Keys": optional. The app does not check keys today, so treat the key as a receipt and a support identifier. If enforcement comes later, validate against Polar's licence key API from the app; that is a source change.
5. Checkout link and refund policy text (14 days, see `listing.md`). Test with a 100% coupon before announcing.
6. On each update: upload the new DMG to the same benefit, keep the previous one for a month, email buyers through Polar.

## 6. Hammerspoon: can the Pro build ship without it?

Short answer: one mode, yes today. Two modes on two hotkeys, no.

Why: an in-app hotkey fires either `transcribe` or `transcribe_with_post_process` (`src-tauri/src/settings.rs` lines 945 to 964, `src-tauri/src/shortcut/mod.rs` lines 318 and 597, `src-tauri/src/transcription_coordinator.rs` line 567). The post-process binding always uses the single global `post_process_selected_prompt_id`. Per-dictation routing exists only on the CLI path (`--prompt-id`, `--model`), which is why Clément binds the two modes in `~/.hammerspoon/init.lua` through `/Users/clement/handy-modes/mode1-cleanup.sh` and `mode2-structured.sh`.

No-code fallback for a v0 or for power users: a macOS Shortcut with a "Run Shell Script" action calling `/Applications/[NAME].app/Contents/MacOS/[name] --toggle-post-process --prompt-id mode2_structured --model mlx-community/Qwen2.5-32B-Instruct-4bit`, given a keyboard shortcut in the Shortcut details. It works without Hammerspoon or Raycast, but Shortcuts adds latency and asks for permission on first run. Not good enough for a paid product.

Smallest in-app replacement (estimate: one day including tests):

1. `src-tauri/src/settings.rs`: make `PostProcessOverride` serialisable (`Serialize`, `Deserialize`, `Type`). Add a settings field `post_process_routes: HashMap<String, PostProcessOverride>` keyed by binding id. Add a second default binding `transcribe_with_post_process_2` (name "Mode 2", default `option+shift+space`) next to the existing ones. Default routes: `transcribe_with_post_process` to `mode1_cleanup` + `mlx-community/Qwen2.5-14B-Instruct-4bit`, `transcribe_with_post_process_2` to `mode2_structured` + `mlx-community/Qwen2.5-32B-Instruct-4bit`. Bump the schema version and migrate.
2. `src-tauri/src/transcription_coordinator.rs` line 567 and `src-tauri/src/shortcut/mod.rs` lines 318 and 597: treat `transcribe_with_post_process_2` as a post-process binding (same "post-processing disabled" guard).
3. Where a keyboard binding turns into a coordinator input, look up `post_process_routes.get(binding_id)` and pass it as the `route` that `send_external_input(binding_id, source, route)` already accepts. The binding, single-consume and cancel semantics come for free from `PostProcessOverrides`, which has tests.
4. Frontend: the bindings map is generic, so the new binding shows up in the shortcuts list once it exists in defaults. Add two selects per post-process binding (prompt, model) in `src/components/settings/post-processing/PostProcessingSettings.tsx`, writing to `post_process_routes`.
5. Keep the CLI path untouched. Raycast and Hammerspoon users keep working.

After this change the product needs no Hammerspoon, and the listing can promise "two hotkeys, two modes, out of the box".
