# Polar listing: [NAME]

Written 2026-09-15, corrected the same day after an outside review. `[NAME]` is the product name from `licence.md`. Never use "Handy" in the title, URL or thumbnail. Language rules: short sentences, say what the thing does, no "AI-powered", no "instant". Every claim below matches `feature-gap.md`; if the two disagree, `feature-gap.md` wins and this file is wrong.

## Not for sale until

All four are false today (see `feature-gap.md`, "Single next step"). Nothing goes on Polar before all four are true.

1. The two mode prompts, `mode1_cleanup` and `mode2_structured`, ship in the app defaults (`default_post_process_prompts()` in `src-tauri/src/settings.rs`). Today they exist only in a settings backup on Clément's Mac.
2. One hotkey per mode works inside the app, with no Hammerspoon, Raycast or shell script (`build-runbook.md`, section 6). Today the second mode needs the command line.
3. The updater and the bundle id are detached from upstream: no cjpais endpoint, no cjpais public key, an identifier other than `com.pais.handy`.
4. One outside user, on a 16 GB Apple Silicon Mac, sets up the model server from the guide alone and completes the two-mode workflow: speak rough thoughts, review the prompt in the preview, paste; then one Cleanup dictation.

After the gate and before the first sale, in this order: the name and icons (`licence.md`), the signed and notarised DMG (`build-runbook.md`), then extra prompt packs. Not before.

## Price: $29, final after the outside-user test

$29, the top of the approved range: every sale carries real support (a model server to install, 8 to 17 GB of downloads, three macOS permissions), and $19 does not pay for the email that follows a difficult install while $29 does. The final price is set after the outside-user test in gate item 4, using how much help that user needed.

Refund line at checkout: "14-day refund if [NAME] does not run on your Apple Silicon Mac as described."

## Title

[NAME]: speak rough thoughts, paste a useful prompt

## Short description (card)

Speak rough thoughts. Review a useful prompt. Paste. All of it on your Mac.

## Description

[NAME] is a macOS dictation app for people who talk to Claude, ChatGPT or Codex all day. Press a key, think out loud, release. Whisper transcribes on your Mac. A local language model rewrites the transcript into a prompt: the ask first, then constraints, context and format. The prompt opens in an editable preview. Fix a line if you want, press Cmd+Enter, and it lands in whatever app is focused.

That is the whole idea: speak rough thoughts, review a useful prompt, paste.

**Two prompts, one pipeline.** Promptify does the rewrite above. Cleanup does less: it removes fillers, false starts and repeated words, fixes the names you taught it, and keeps your wording, for Slack, email and notes. You pick which prompt runs from Settings. One hotkey per prompt, with no extra tools, is a condition of sale (see the gate above).

**Editable preview.** Long rewrites never paste blind. The preview shows the text with word and token counts. Esc cancels. Cmd+Enter pastes.

**Live subtitles.** While you speak, a draft transcript scrolls in the recording overlay so you know the microphone hears you. Draft only, never pasted. Needs macOS 26 on Apple Silicon, and today it sits behind Settings > Advanced > Experimental.

**Your words.** A custom-words list nudges Whisper toward your product and people names.

**What is inside** (what the buyer gets at sale time; items marked "gate" do not exist in the current build)

- A signed and notarised build for Apple Silicon Macs (gate: not yet signed).
- The two prompts, Cleanup and Promptify, preinstalled (gate item 1).
- One hotkey per prompt (gate item 2).
- A setup guide for the local model server (LM Studio or mlx-lm) with the exact models and settings the author uses.
- Email support and updates for a year.

Not inside at launch: extra prompt packs. They come after the gate.

**What you need**

- A Mac with Apple Silicon (M1 or later). Intel Macs are not supported.
- macOS 14 or later, untested below the author's macOS 26. Live subtitles need macOS 26.
- Disk space for models. Whisper large: 1 GB, downloaded by the app on first run. Cleanup model (Qwen2.5 14B, 4-bit): about 8 GB. Promptify model (Qwen2.5 32B, 4-bit): about 17 GB. Both are downloaded once by your model server.
- Memory. Cleanup should run on 16 GB and be comfortable on 24 GB. Promptify should need 32 GB and be comfortable on 48 GB. On a 16 GB Mac, use Cleanup only or point Promptify at the 14B model. These are estimates from model sizes: nothing smaller than the author's machine was tested. Gate item 4 replaces "should" with numbers.
- A local model server you run yourself: LM Studio (free, no terminal) or mlx-lm. The guide covers both. Any server that speaks the OpenAI API works, including Ollama.
- Permissions on first launch: Microphone, Accessibility (to paste), and Speech Recognition if you turn on live subtitles.

**What it is not**

- Not streaming dictation. You press, speak, release. Subtitles are a draft, not the output.
- Not a meeting recorder. No speaker separation.
- Not cloud. Nothing leaves the Mac unless you point the model server at a remote API yourself.
- Not Windows or Linux.

**Built on open source**

[NAME] is built on Handy, the open-source speech-to-text app by CJ Pais (MIT). It is an independent fork, not affiliated with or endorsed by the Handy project. The fork's source is public. You pay for the signed build, the guide and support, not for the code.

## FAQ

**Is this just Handy with a different icon?** No. It adds routing of one dictation to a chosen prompt and model, an editable preview for long rewrites, live draft subtitles, and a safer default for global hotkeys that avoids a system-wide input freeze. The changes are public on GitHub.

**Why pay if the code is free?** Building it yourself takes Xcode, Rust, a compile and a signing certificate to avoid Gatekeeper warnings. You are paying to skip that, plus the guide and someone to answer email.

**Does my voice leave the Mac?** No. Transcription and the language model both run locally. The app makes no network calls except to download the Whisper model once and, if you leave it on, to check for updates.

**Do I need Hammerspoon, Raycast or a terminal?** For hotkeys, no, once gate item 2 is done; the product is not sold before that. For the model server, LM Studio needs no terminal; mlx-lm needs one `pip install` and one command.

**Which languages?** Whisper handles most languages. The two prompts are tuned for French and English, including sentences that mix both.

**Can I use my own prompts?** Yes. Prompts are plain text in Settings. Each prompt can open the preview or paste directly.

**Can I use a smaller model?** Yes. Any model your server exposes can be selected. Quality drops below 14B for Cleanup. The guide lists what the author tested and rejected.

**Does it work with Claude Code, Cursor, ChatGPT?** Promptify writes a prompt into the preview; Cmd+Enter pastes it into whatever app is focused.

**Refunds?** 14 days, no questions, if it does not run on your Apple Silicon Mac as described.

## Thumbnail brief

Goal: match the look of `/Users/clement/projects/framer-components/docs/assets/listing/` (thumbnail 1600x1200, gallery 1920x1080). Same Paper source style, new artboard set `[NAME] ·`.

- Ground: dark graphite `#141518` with a vertical gradient, two radial blooms behind the subject (warm ivory and amber), a floor vignette, a 1 px top light. Copper accent for one element only.
- No text anywhere. Subtitle lines and preview lines are greeked: rounded bars in warm greys (`#ACA69F`, `#948D85`), never letters. No keycap glyphs, no logos, no wordmark.
- Subject, drawn at 2x: the preview panel card front and centre, four greeked lines and a copper dot for the pasted prompt. Behind it, offset down and left, the recording overlay pill with waveform bars mid-animation and one greeked subtitle line. The composition reads speak, then review.
- Surfaces: white cards get a white to `#F4F4F5` gradient, an inset top rim and the five-layer shadow from the Framer set. The dark overlay pill gets a gradient fill, a lighter rim and a deep shadow.
- Export the thumbnail at 1600x1200 and a 1920x1080 crop. Check Polar's current media sizes before upload; the Paper source re-exports at any scale.
- Gallery images (six, 1920x1080): preview panel, overlay with subtitles, the prompts list in Settings, the model server settings, the custom-words list, a "nothing leaves the Mac" privacy card. Same ground, same rules, greeked text everywhere except real UI screenshots, which may carry text.

## Author's Mac, for any latency claim

The blog post (`/Users/clement/projects/clementrog/content/handy-local-llms.mdx`) reports medians of 3.9 s (Cleanup, Qwen 14B) and 10.7 s (Promptify, Qwen 32B) from key release to paste, from 37 runs logged 2026-05-07 to 2026-05-11. This Mac is an Apple M5 Max with 128 GB today; confirm it was the same machine in May before quoting the numbers, and quote them with the machine named. They are not in the description above for that reason.

## Sources

- Polar file downloads (up to 10 GB per file) and benefits: https://polar.sh/features/benefits and https://polar.sh/docs/introduction
- Polar fees (5% + 50 cents on the free plan): https://dodopayments.com/blogs/polar-sh-review and https://makerkit.dev/pricing-calculator/polar
- Polar licence keys: https://licenseseat.com/alternative-to-polarsh
