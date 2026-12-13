## BBC Mods v0.7.16 + BBC Mod Manager v0.3.17 — Patch Notes

### Classic Mode v0.2.3 (`bbc_mods.dll`) — Kill Allies, Partner & Neighbor Combat Fix (#12)
- **Fixed aiming, shooting, and killing partner (Lucia), neighbors, companions, and mission allies:**
  - **Clean aiming (identical to regular NPCs):** Redirected all 9 player-aiming `IsFriendly` call sites across the gun-aim task FSM (`0x141240ff1`), lowered-muzzle animation condition (`0x1443ffd80`), weapon-aim hold (`0x1404e952a`), aim-assist target picker (`0x14351f331`), `CPlayerTargeting` reticle/aim-assist validator (`0x140dd5e68`), gun-action friendly gate (`0x1436edcf4`), `TargetingUpdateLocks` (`0x14103d139`/`0x14103d32f`), and vehicle lock-on (`0x1428054e0`), plus `FindWeaponSafetyBlockedTarget`, `LockOnFriendlyFilter`, `GunTaskFriendlyGate`, `CanFireFriendlyGate`, and `FireBullet` aim-assist — leaving all AI/social/dialogue callers untouched.
  - **Consistent trigger pulls & reticle:** Hooked `IsTargetingBlocked` (`0x140d1bb00`), `CanFireWeapon` (`0x1403497a0`), and `CanFireAtVehicle` (`0x140d1cc80`), cleared `[CPlayerTargeting + 0x15f3]`, and fixed `CanFireAtEntity` / `FindWeaponSafetyBlockedTarget` so vehicles, props, and downed non-essential NPCs no longer flip the reticle defensive or re-arm dry-fire locks.
  - **Full bullet impact & lethal damage:** Expanded `CDamageProofsComponent` (`comp_0x4f`) and `CPedFlags` stripping, hooked `SetCompanionProofs`, `SetEntityProofBit` (`0x1403dd960`), `ApplyHealthConfig` (`0x14151a630`, stopping lazy mid-fight invincibility re-locks), `CanBulletCollideWithEntity`, `BulletHitPredicate1`, `CanBulletDamageEntity`, `CanEntityTakeDamage`, and `CWeaponDamageEvent::Apply`.
- **Live-verified in-game** on **VODKA** (`70/70` Classic Mode hooks + 1 live patch, smooth aiming and trigger pulls matching normal NPCs, full bullet hits & kills on neighbors/allies/partner).

### First Person v0.1.1 (`bbc_mods.dll`) — VODKA v0.7.0+ Compatibility Fix (#14)
- **Fixed First Person not loading on VODKA v0.7.0+:** VODKA v0.7.0's new First-Person FOV feature redirects `call PropagateFrame` (`title+0x00c6_cb20`) before title startup, which previously tripped First Person's exact-bytes check on the `call` displacement and prevented the mod (and its Mod Settings tab) from installing.
- **Clean pre-call chaining:** First Person now validates `lea rcx, [rsp+0x1d0]` (`+0x00c6_cb18`), the `0xE8` call opcode (`+0x00c6_cb20`), and `PropagateFrame` (`+0x00f5_1cb0`), decodes the live call target, and installs a register-preserving pre-call thunk that tail-jumps to the previous target — keeping VODKA v0.7.0's own F7 first-person and F10 FOV slider intact alongside BBC First Person, while remaining 100% compatible with LARP and older VODKA builds.
- **Live-verified in-game** on **VODKA v0.7.0** (`call PropagateFrame` chained cleanly, `4/4 hooks placed`, Mod Settings tab present, view 4 / F4 first-person toggle working cleanly).

### VISF — VI Sex Framework (WIP) v0.1.6 (`bbc_mods.dll`)
- **NEW — Pester (Native GTA 6 Dating App / Tinder Parody, `app_dating` / `UiDatingApp`):**
  - Injects a native **`Pester`** app tile & home screen banner onto Jason's smartphone alongside **Fappages** (`app_news`) and **Mandy Bootycall** (`WhatUp!`), with full keyboard, mouse, and controller support and zero savegame mutation.
  - Curated roster of **20 Vice City women** (17 diverse Vice City Gym & Workout women + 3 Ocean Beach bikini women — *Valeria, Imani, Kira, Chloe, Brianna, Camila, Bailey, Kat, Andy, Priya, Mei, Elena, Nia, Sofia, Gabriela, Skylar, Tasha, Zoe, Monique, Aanya*) with custom photorealistic `512×1024` Vice City profile photos, bios, gym/beach occupations, and verified real Vice City pickup spots (*Ajax Gym, Venus Fitness, Zenith Gym, Dynamix Fitness, Ocean Beach*).
  - **Native Swipe Deck & Match Flow:** Pressing **Dislike** keeps everyone in the deck and wraps smoothly back around (`(cur + 1) % 20`) so a misclick never loses anyone; pressing **Like** transitions natively into GTA 6's **"IT'S A MATCH!"** screen (`SCRN_App_Dating_Match`) displaying Jason's avatar (`CONTACT_JASON`) alongside her photo, with a native **`Message <Name> on WhatUp!`** `CUiPrompt`.
  - **Free (`$0`) WhatUp! Meetup Handoff:** Dispatches her real 3D in-game ped (`model_key` + gym/beach `outfit_id`) to meet at her Vice City gym/beach or walk up to Jason's crib, complete with exact skin-tone-matched nipples, areolas, and whitelisted `FEM_GENITALS`.
- **NEW — Custom Circular Phone App Icons (Pester & Fappages):**
  - Replaced stock placeholder icons with custom 128×128 glossy circular iFruit-style icons: a coral-orange to hot-pink **Tinder flame** for **Pester** and a Vice City neon-magenta/violet **`"FP"` + heart** badge for **Fappages** (used on both the home screen tile and inside Fappages listings/articles).
- **NEW — 1-Click Pester & Fappages UI Art Patcher & Missing-Patch Warnings (BBC Mod Manager v0.3.17 + Standalone `Pester-UI-Patcher.exe`):**
  - BBC Mod Manager automatically detects whether your GTA 6 `data\ttdb\ui\ttdb_ui.ttpf` has been patched yet — **never auto-applying without permission**, instead showing a clear clickable warning bar on both the **Mods** and **Install** tabs (plus a prompt when enabling VISF or clicking **Play** while unpatched). Clicking the warning jumps directly to **Mods → VISF → Pester & Fappages UI Art Patch**, or clicking **Apply Now** applies the patch directly from the warning message in ~0.4 seconds.
  - Added 1-click **Apply Pester & Fappages UI Patch** and **Restore Original UI Archive** right inside **BBC Mod Manager → Mods → VISF** (auto-detects your GTA 6 folder from `launcher-config.json` on VODKA or `game-dir.txt` on LARP), plus standalone **`Pester-UI-Patcher.exe`**.
  - Patches ONLY 22 unused dedicated-chunk slots in `data\ttdb\ui\ttdb_ui.ttpf` in ~0.4 seconds, automatically saves a `ttdb_ui.ttpf.bbc-orig` backup, verifies the patched output, and redistributes zero copyrighted Rockstar game files.
- **Live-verified in-game** on **VODKA** (`36/36 hooks placed`, both custom phone home screen icons, all 20 Pester AI portraits, swipe deck + infinite Dislike loop, Match screen, free WhatUp! handoff, 3D ped arrival, and safehouse intimacy scene).

### Honest Limitations (VISF WIP)
- **One-time UI Art Patch required for custom Pester portraits & icons:** Without running **Apply Pester & Fappages UI Patch** (in BBC Mod Manager or `Pester-UI-Patcher.exe`), Pester and Fappages still function without crashing, but show stock unused icons and stock card-back placeholders.
- **Free-roam Jason only:** Pester, Fappages, and Mandy Bootycall stay hidden during active missions and while playing as Lucia.
- **Non-persistent match history:** Pester matches and swipe position reset on game restart / save reload by design (zero savegame mutation).
- **Shared intimate audio & text-only WhatUp! replies:** Pester dates spawn their real 3D GTA 6 ped models/outfits with skin-tone-matched anatomy; in-scene audio uses VISF's shared native VOFX voice pool and WhatUp! meetups are text-only.
- **One active companion at a time & WIP multi-mod notice:** Send your current partner home (or start a new chat) to switch companions; if you hit glitches alongside other mods, disable other mods while using VISF.

### Included Mods
- **Mod Settings** v0.2.0 (`Pause Menu → Mod Settings`)
- **Custom Radio & Free Spotify** v0.2.4 (`custom_radio.dll`)
- **Undress, Character Swap & Wardrobe** v1.0.2 (`bbc_mods.dll`) + **Mandy Skin & Areola Texture Patcher**
- **Classic Mode** v0.2.3 (`bbc_mods.dll`)
- **First Person** v0.1.1 (`bbc_mods.dll`)
- **VISF — VI Sex Framework (WIP)** v0.1.6 (`bbc_mods.dll` + Pester + Fappages + Mandy + 19 bundled `.panim` animations, opt-in)

### Downloads
- **`BBC-Mod-Manager.exe`** (v0.3.17) — 1-click installer, mod switcher, **Pester & Fappages UI Art Patcher** (with clickable unpatched warnings & direct Apply Now), **Mandy Skin & Areola Texture Patcher**, VODKA & LARP support & 1-click switcher, LARP updater & auto-updater (recommended).
- **`Pester-UI-Patcher.exe`** — Standalone 1-click Pester & Fappages UI Art Patcher (20 AI portraits + custom Pester & Fappages phone icons).
- **`Mandy-Areola-Patcher.exe`** — Standalone 1-click Mandy Skin & Areola Texture Patcher.
- **`bbc-mods-universal-0.7.16.zip`** — Universal DLL package (`bin/xinput1_4.dll`, `bin/bbc_mods.dll`, `bin/mods/custom_radio.dll`, `mods/intimacy/packs/*`, Custom Radio tools, and `PATCH-NOTES.txt`) for VODKA v0.6.3–v0.7.0+ and LARP v1.2.2+.
- **`PATCH-NOTES.txt`** — Full patch notes for this release.
- **`catalog.json`** — Update manifest used automatically by BBC Mod Manager.
