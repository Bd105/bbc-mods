## BBC Mods v0.7.11 + BBC Mod Manager v0.3.15 — Patch Notes

### VISF — VI Sex Framework (WIP) v0.1.5 (`bbc_mods.dll` + 2 Animation Packs)
- **Standalone repository:** **[github.com/fxceless/VISF](https://github.com/fxceless/VISF)**
- **NEW — Fappages (Native Backpages-Parody Smartphone App):**
  - Injects a native **`Fappages`** app tile and native bottom app-name pill (`Fappages`) onto Jason's smartphone home screen via `UIDataModel::PushPropertyToTarget` (`0x14100AE30`), working seamlessly on **keyboard, mouse, and controller** with zero savegame mutation.
  - Browse **10 Vice City escorts** (*Pricilla Pace, MonaLi$a, Jada, Kat, Sassy, Honey, Angel, Malena, Amber, Vicki*) in a classic mobile Backpage classifieds feed & ad detail view using native in-game portraits (`ttdb_ui.ttpf`).
  - Native **`Text <Name> to Book ($...)`** `CUiPrompt` hands straight into **WhatUp!** for authentic Backpage text booking, dispatches the chosen escort (walk-up at Jason's crib or club pickup), equips exact skin-tone-matched nipples, areolas, and whitelisted `@123e010` female genitals, and deducts her listed rate from Jason's real cash wallet when sent home.
  - **Mandy's Contact & WhatUp! Profile Picture:** Updated Mandy's avatar from generic `CONTACT_DEFAULT` to GTA 6's built-in stock `CONTACT_MANDY` portrait (`0x70274b59cd285231`).
- **Hair & Clothing Physics Stability:**
  - Suppressed SMH strand-hair simulation/colliders during paired scenes and cleared stale standing `CAnimDirectorComponentSecMo` body colliders (`[secmo + 0xC4] = 0`) so kneeling/lying hair never stretches or deforms against frozen standing capsules.
- **Floor & Furniture Boundary Collision Fixes:**
  - Added synchronous native `WorldProbe` raycasts (`0x1451AE520`, flags `0x2084` / `0x4`) when anchoring scenes, automatic per-stage lying floor-clearance lift, and wall-sliding / floor-clamped scene nudging.
- **Escort Streaming & Look Loading Fixes:**
  - Expanded look matching across all outfit looks (`0..512`) with default-look fallback, switched `RVA_LOAD_LOOK` to native `flags = 0x22` with resolved 12-byte look readback, tracked nude-pack preloading by `model_num` (fixing `CPedPool` pointer reuse across consecutive escorts), and latched the booked escort across WhatUp! typing animations.
- **Live-verified in-game** on both **VODKA** and **LARP** (`36/36 hooks placed`, native `Fappages` home screen banner, all 10 escorts spawning cleanly with zero crashes, skin-tone-matched genitals, hair & boundary fixes, and real wallet cash deduction).
- **⚠️ Multi-Mod Compatibility Warning (WIP):** VISF is still a Work In Progress — **having other mods enabled alongside VISF may potentially cause bugs or conflicts**.

### Included Mods
- **Mod Settings** v0.2.0 (`Pause Menu → Mod Settings`)
- **Custom Radio & Free Spotify** v0.2.3 (`custom_radio.dll`)
- **Undress, Character Swap & Wardrobe** v1.0.2 (`bbc_mods.dll`) + **Mandy Skin & Areola Texture Patcher**
- **Classic Mode** v0.2.2 (`bbc_mods.dll`)
- **First Person** v0.1.0 (`bbc_mods.dll`)
- **VISF — VI Sex Framework (WIP)** v0.1.5 (`bbc_mods.dll` + 19 bundled `.panim` animations, opt-in)

### Downloads
- **`BBC-Mod-Manager.exe`** — 1-click installer, mod switcher, Mandy Skin & Areola Texture Patcher, LARP & VODKA support & 1-click switcher, LARP updater & auto-updater (recommended).
- **`Mandy-Areola-Patcher.exe`** — Standalone 1-click Mandy Skin & Areola Texture Patcher.
- **`bbc-mods-universal-0.7.11.zip`** — Universal DLL package (`bin/xinput1_4.dll`, `bin/bbc_mods.dll`, `bin/mods/custom_radio.dll`, `mods/intimacy/packs/*`, Custom Radio tools, and `PATCH-NOTES.txt`) for LARP v1.2.2+ and VODKA v0.6.3+.
- **`PATCH-NOTES.txt`** — Full patch notes for this release.
- **`catalog.json`** — Update manifest used automatically by BBC Mod Manager.
