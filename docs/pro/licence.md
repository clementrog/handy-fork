# Licence: selling a modified Handy build

Written 2026-09-15 against `main` at a757bfa. Verdict first, details after.

## Verdict

- MIT allows selling a modified build. No royalty, no obligation to release source.
- You must keep CJ Pais's copyright line and the MIT permission notice in every copy. Ship the LICENSE text inside the .app and in the DMG.
- You may not call the product "Handy" or "Handy Pro". Upstream reserves the name, logo, icon and brand assets. Rename before the first sale.
- Your own additions are already MIT: they sit in a public fork under the repo LICENSE. Keep the code MIT. Make the product name, icon, prompt packs, guide and listing proprietary. Sell convenience and support, not code.

## What the upstream licence says

File: `/Users/clement/projects/handy-fork/LICENSE` (MIT, "Copyright (c) 2025 CJ Pais").

One grant, two conditions:

- Grant: use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies. Selling is named explicitly.
- Condition 1: "The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software."
- Condition 2: the software comes with no warranty. Your customers get a warranty only if you give one (the Polar refund policy).

MIT says nothing about trademarks. Silence means no trademark grant.

## What upstream says about the brand

`README.md`, section "License", line 529:

> Handy is open-source software, but the Handy name, logo, icon, and brand assets are not open-source. Unofficial forks, rewrites, and redistributions must use their own branding and must not imply endorsement or affiliation.

Observed facts:

- No TRADEMARK file and no registered-mark notice in the repo. The claim rests on the README plus common-law use (handy.computer, public releases since 2025). Treat it as binding. A rename costs half a day. A dispute costs more.
- Brand assets in the tree that must be replaced: `src-tauri/icons/*` (icon.icns, icon.png, logo.png, Store logos), `src-tauri/resources/handy.png`, `handy_warning.png`, the `tray_*.png` set, `recording.png`, `transcribing.png`, and `sponsor-images/*`.
- Name in code: `productName: "Handy"` and `identifier: "com.pais.handy"` in `src-tauri/tauri.conf.json`; `description = "Handy"` in `src-tauri/Cargo.toml`; tray title in `src-tauri/src/lib.rs:965`; `X-Title: Handy` request header in `src-tauri/src/llm_client.rs:152`; 17 occurrences in `src/i18n/locales/en/translation.json` plus 23 other locales; 18 frontend `.ts`/`.tsx` files mention "Handy" (About, onboarding, update checker).
- The bundle identifier embeds the author's name and collides with the upstream app on the same Mac: same data folder `~/Library/Application Support/com.pais.handy`, same TCC grants, same Launch Services record. It must change for technical reasons too.

## What attribution is allowed

Nominative use is fine: say what the product is built on, once, factually.

Suggested wording for the About screen, the listing and a NOTICE file:

> Built on Handy, the open-source speech-to-text app by CJ Pais (MIT). This product is an independent fork. It is not affiliated with or endorsed by the Handy project.

Do not: use the Handy icon or wordmark, put "Handy" in the product name, domain, bundle id or tagline, or link to handy.computer as if it were the product site.

## Keep the name or rename

Rename. Two options:

| Option | Bundle id | Why | Check before committing |
|---|---|---|---|
| Sotto | `dev.clementrog.sotto` | From "sotto voce". Short, reads the same in French and English, hints at speaking quietly to your Mac. | EUIPO and USPTO search, Mac App Store search, GitHub and npm names, `sotto.app` availability |
| Utter | `dev.clementrog.utter` | Plain English verb. Easy to say and to spell in a support email. | Same searches. A common word makes a weak mark, which cuts both ways. |

Fallback if both are taken: a descriptive name such as "Local Dictate". Hard to protect, impossible to be sued over.

Whatever the name: regenerate the icon set (`bun run tauri icon <source.png>`), redraw the tray PNGs, change `productName`, `identifier` and the Cargo description, and search-and-replace across the i18n files. Budget half a day.

## Licensing your own additions

Facts:

- The fork is public at github.com/clementrog/handy-fork (git remote `myfork`). Every commit there sits under the repo LICENSE. The CLI routing, the preview panel, the live subtitles and the HandyKeys hardening are already MIT. That cannot be pulled back.
- MIT does not require you to publish future changes. Pro-only code could live on a private branch.

Recommendation:

- Code: keep MIT and keep the fork public. It matches the post, keeps the option to upstream features later, and removes any "closed fork" criticism. Anyone can rebuild it for free. That is fine: the product is the signed build, the packs, the guide and the support.
- Product assets (name, icon, prompt packs, setup guide, listing copy, thumbnails): "© 2026 Clément Rog. All rights reserved." Add a one-paragraph licence to the Polar product: personal use, install on the Macs you own, no redistribution of the packs.
- Prompt packs: copyright on prompt text is thin in the EU and the US. Do not build the business on protecting them. Build it on updates and curation.

## What goes in the bundle and the DMG

1. `LICENSE` (upstream MIT text, unmodified) copied to `src-tauri/resources/LICENSE-Handy.txt`. `bundle.resources` is `resources/**/*`, so it ships under `Contents/Resources/resources/`.
2. `NOTICE.txt` next to it with the attribution paragraph and the third-party list.
3. The same two files at the DMG root. `bundle_dmg.sh` copies only the .app, so add them through `bundle.macOS.files` or copy them in after the build.
4. About screen: a "Licences" link that opens the NOTICE (`src/components/settings/about/`).

Third-party notices to include (bundled in the binary or resources):

- Tauri and its plugins: MIT or Apache-2.0.
- whisper.cpp and ggml via transcribe-cpp: MIT.
- Silero VAD model (`src-tauri/resources/models/silero_vad_v4.onnx`): MIT.
- ONNX Runtime via transcribe-rs: MIT.
- Rust crates: generate the list from `src-tauri/` with `cargo license` or `cargo about` and paste it. Verify transcribe-cpp, transcribe-rs and handy-keys (all by cjpais) before shipping.

Models the customer downloads at runtime are not redistributed by you, so they need no notice in the bundle. For the guide: Whisper (MIT), Qwen2.5 14B and 32B Instruct (Apache-2.0), Parakeet (CC-BY-4.0).

## Checklist before the first sale

- [ ] Product renamed, icon replaced, bundle id changed.
- [ ] LICENSE and NOTICE in the bundle and at the DMG root.
- [ ] Attribution paragraph in About and on the listing.
- [ ] No "Handy" in the listing title, URL, thumbnail or domain.
- [ ] Updater no longer points at cjpais releases (see build-runbook.md).
