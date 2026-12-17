## BBC Mods v0.7.51 + BBC Mod Manager v0.3.51 — Patch Notes

### VI CBBE — Body Studio & VI OBody v1.4.2 (`mods/vi_body.dll`)
- **NEW — Native `Make NPC Naked` Toggle Inside VI OBody (`ON` / `OFF`):**
  - Added a **`Make NPC Naked`** (or **`Make Naked`** on yourself) toggle right below `Random Preset` in VI OBody.
  - Snapshots the ped's exact worn outfit, strips all 42 clothing/underwear/footwear/accessory slots atomically, applies skin-tone-matched nude anatomy for **Lucia**, **Mandy**, **Vicki**, and all 4 ambient female skin-tone tiers (`613`-entry head hash table + main-thread `EveryFrameStream` nude pack preloading), prevents companion NPC Lucia from auto-redressing via a per-NPC `APPLY_OUTFIT` guard (never blocking the local player's Wardrobe/Stores), and restores the exact saved outfit on toggle `OFF`.
- **NEW — Inline `Save New Preset (Type Name)` Directly Inside VI OBody:**
  - Added Wardrobe Body Studio's inline native preset naming directly inside OBody (keyboard typing + controller character picker, blinking cursor, input swallowing).
- **VI OBody Selection, Persistence & Coexistence Fixes:**
  - Changed OBody to **select-only** (hovering presets no longer changes the body; selecting applies & saves to disk while keeping OBody open), fixed companion Lucia disappearing on close (never freezing story protagonists in `HELD_NPC_PED`), and moved all `vi_body` local text/node hashes to disjoint `0xBEBE_9000..=0xBEBE_97FF` (fixing the Pester phone label collision).

### VISF — VI Sex Framework (WIP) v0.1.16 (`bbc_mods.dll`)
- **Live Body-Shape Morph Preservation During Scenes (VISF#16):**
  - Preserves live VI CBBE / OBody bone-sculpt body-shape morphs across paired animations, breast physics, butt physics, and Actor 0 with zero per-frame heap allocation.
- **Apartment Pole, VIP Lap Dance, Clipping, Gamepad & Club Fixes (#50):**
  - Fixed apartment stripper pole grounding, 2F VIP lap dance alignment, paired arm-through-torso clipping, gamepad movement controls, Stage Lingerie outfit, and Jason's stuck club prompt.

### BBC Mod Manager v0.3.51
- Updated built-in catalog (`v0.7.51`) and universal DLL bundle for **VI CBBE v1.4.2** and **VISF v0.1.16**.

---

## BBC Mods v0.7.50 + BBC Mod Manager v0.3.50 — Patch Notes

### Chainsaw Weapon (WIP) v0.1.6 (`mods/chainsaw.dll`)
- **Fixed Chainsaw Revving During Game Boot / Loading / Cutscenes:**
  - Gated the script tick strictly on active, visible, interactive on-foot freeroam (`IS_SCREEN_FADED_IN`, `!IS_SCREEN_FADED_OUT`, `camDominantDirector == camGameplayDirector`, no blocking UIApps such as Map/Phone/Shop/Wardrobe/Creator, not in a vehicle, and not dead/dying) with immediate silent teardown outside freeroam.
  - Added `audio::hard_silence()` and fixed `SampleEngine::render()` so hard-muting cancels pull-start and the 200 ms shutoff tail cleanly while keeping the natural wind-down on manual holster.
  - Gated direct mouse/XInput polling on game-window foreground focus (`GetForegroundWindow` PID check), ignored controller attack/aim while holding `LB` (Weapon Wheel), and guarded `chainsaw.equip_now` until freeroam has been entered.
- **Fixed Spawning Holding the Chainsaw (e.g., on Jason):**
  - Added a spawn / character-switch / post-fade disarm guard (`WEAPONSPEC_UNARMED_DEFAULT` `0x5595_784F`) that catches save-persisted or delayed loadout equips (`0xED6E_6008`) during the post-spawn settle window as well as background auto-grant hand-equips, holstering silently to Unarmed while keeping Chainsaw ready on the Weapon Wheel.
- **Fixed Floating Accessories While Holding the Chainsaw:**
  - Captured and re-projected `Watch_Root` (`Watch_Case`) and any root-parented (`parent_idx <= 0`) `part1+` wearable accessory bones rigidly from their pre-IK nearest anchor bone (`RB_L/R_Wrist01`, hands/forearms, head/neck/spine) onto the post-IK skeleton, writing both local rotation and translation and caching them for idempotent `crSkeleton::Update` replays with automatic rescan on outfit/accessory changes.

### BBC Mod Manager v0.3.50
- Updated built-in catalog (`v0.7.50`) and universal DLL bundle for **Chainsaw Weapon v0.1.6**.

---

## BBC Mods v0.7.49 + BBC Mod Manager v0.3.49 — Patch Notes

### VI CBBE — Body Studio v1.4.1 (`mods/vi_body.dll`)
- **Fixed Barber Shop Hairstyle Selection Equipping Body Studio Preset on Jason:**
  - Added immediate Safehouse Wardrobe / Body Studio teardown in `GET_CATALOG_SUBCATEGORIES` (`hook_cat_subcats`) whenever any non-wardrobe shop catalog is queried (Barber Shop `0x50D3_744E` / `0xE993_EC0D`, Hair Salons, Nail Salons, Clothing Stores, and Tattoo Parlors).
  - Fixed `cat_list_contains_hash` reading `cl[3]` (`+0x18`, always `0`) instead of `cl[1]` (`+0x08`, `elems_ptr`) and gated `on_ui_event_cb` so non-wardrobe `CategoryList` updates can never remap Jason's `body_tab_idx` onto Barber Shop tabs.
  - Added an authoritative live `SHOP_ROOT` `ItemSource` verification guard in `hook_ui_push_event` and `tick` so `SHOP_MENU` `Select` / `Adjust` / `Option` inputs are never swallowed or routed into `select_row()` outside the Safehouse Wardrobe `BODY STUDIO` tab.
  - Added `wardrobe_naked::on_non_wardrobe_catalog()` cleanup so Naked Wardrobe session state never lingers into shops or salons.

### BBC Mod Manager v0.3.49
- Updated built-in catalog (`v0.7.49`) and universal DLL bundle for **VI CBBE v1.4.1**.

---

## BBC Mods v0.7.48 + BBC Mod Manager v0.3.48 — Patch Notes

### Lucia Emotes v0.1.1 (`mods/lucia_emotes.dll`)
- **Fixed Custom Poses (Stars Slot / `.panim`) Teleporting to Vice City & Floating:**
  - Switched `pack_world_pos` / `unpack_world_pos` / `entity_world_pos` to RAGE 9's verified 16-byte 32 m sector coordinate format (`[lx, ly, z, sx | (sy << 16)]`) and added automatic floor-clearance lift (`compute_solo_floor_lift_z`) so all 12 solo `.panim` poses stay anchored cleanly right where Lucia is standing.
- **Fixed Strand Hair & Accessories Stretching During Kneeling / Reclining `.panim` Poses:**
  - Ported the verified 5-hook `smhGroom` (`UpdateBBox`, `BuildSimDispatch`) & `SecMo` (`SyncNodeFlags`, `InitNodeFlags`, `UpdateSecondaryMotion`) hair/cloth protection pipeline into `panim_driver.rs` so strand hair stays cleanly skinned on Lucia's head and resumes full GPU hair simulation on emote exit.
  - Added `SKEL_ROOT`-child delta propagation (`Watch_Root`, `PH_*`, root-parented accessories) and non-facial `part1+` body clothing/necklace/strap bind-pose resets (preserving VI CBBE morphs and `FaceEngine` head/facial bones) so chokers, straps, and accessories stay cleanly attached to her body.
- **Fixed Running in Place After Stopping a Custom `.panim` Pose:**
  - Pinned `FREEZE_ENTITY_POSITION` (`0x03C3_2630`) to `tid == 0` (`[thread_block + 0x1478] = 0`) and avoided redundant re-freezes when switching between `.panim` poses so stopping or moving out of any custom pose always unfreezes Lucia cleanly.
- **Fixed Spawn-Time `SP_Tabs` Use-After-Free Crash (`+0x669cac`):**
  - Triggered 4th `EMOTES` tab injection on `SP_Tabs` final child `2` (`PRE_Tab_Items`) instead of child `1` (`PRE_Tab_Vehicle`), eliminating the `UIContainer::OnAttachedToTree` `m_Children` reallocation UAF while preserving exact wheel layout timing.

### BBC Mod Manager v0.3.48
- Updated built-in catalog (`v0.7.48`) and universal DLL bundle for **Lucia Emotes v0.1.1**.

---

## BBC Mods v0.7.47 + BBC Mod Manager v0.3.47 — Patch Notes

### VI CBBE — Body Studio v1.4.0 (`mods/vi_body.dll`)
- **Full Native Hair, Makeup, Facepaint, Tattoos, Piercings, Grillz, Ethnicity & Skin Shade Studio Inside Safehouse Wardrobe `BODY STUDIO`:**
  - **Native Salon Face-Zoom Camera:** Automatically uses the game's real salon/barbershop close-up face camera while browsing hair, makeup, facepaint, piercings, eyes, lips, or ethnicity rows, and zooms smoothly back out for body sliders.
  - **All Player + NPC Hairstyles (Strictly Gender-Isolated):** `231` female and `257` male hairstyles + `52`/`63` hair colors + Jason facial hair styles & colors right inside `BODY STUDIO`.
  - **Full Mix-and-Match Makeup, Nails & 3D Lips:** Independent rows for Full Presets, Eyeshadow, Eyeliner, Face/Foundation, Blush, Lipstick, Lip Gloss, Lip Liner, Eyebrows (`305` colors), Eyelashes, Fingernails, Toenails, and gender-isolated 3D Lip Sculpting (`FaceEngine` DOFs).
  - **Native Layer-0 Facepaint (`15` Styles, `21` Colors, `4` Finishes, `0–100%` Opacity):** Renders via `CPedDecoration` / `PS_DecorationBlend` cleanly underneath all retail makeup so lipstick, eyeshadow, eyeliner, and blush layer properly over every facepaint style with Glossy / Wet Gloss / Satin / Matte finishes.
  - **Separated Earrings, Piercings, Teeth/Grillz & 8-Zone Tattoos:** Independent Earrings, Earlobe, Left/Right Upper Ear, Nose, Lip, and Left/Right Eyebrow piercings; Teeth/Grillz with live automatic mouth-open preview; and full-body tattoos across Head/Neck, Left/Right Arm, Hands/Fingers, Chest, Back, and Left/Right Leg.
  - **Ethnicity / Race, Body Skin Shade, Skin Tones & Iris Eye Colors:** `6` ethnic head sets, `6` body skin shades (`Porcelain Fair` → `Deep Ebony` + `Match Ethnicity`), `132` native skin tones, and `13` iris eye colors with seamless head-to-toe & nude anatomy matching across Lucia, Mandy, Vicky, and Jason — preserving `Mandy-Areola-Patcher` on default/Light Mandy, providing native calibrated `fr1` areolas on Mandy's other 5 shades, and keeping Lucia & Vicky's native areolas and private areas intact on every shade.
  - **Jason Bodybuilder Lv5 & Jacked Male Body Types + Independent Named Face Presets:** Proportionate male Level 5 steroid/bodybuilder normals & presets for Jason, plus independent Face Preset saving/renaming/loading separate from Body Presets.

### NEW — Salon Plus v0.1.0 (`mods/salon_plus.dll`, Standalone Optional Plugin)
- **Retain Salon Hairstyles & Makeup:** Automatically retains and reapplies your hairstyle, hair color, facial hair, and makeup after sleeping, showering, freshening up, or using "Get Dressed".
- **All Styles at Every Salon:** Unlocks all same-gender hairstyles, hair colors, makeup, and facial hair styles at every salon, hair salon, and barbershop (toggleable independently in BBC Mod Manager & Pause Menu → Mod Settings → Salon Plus).

### BBC Mod Manager v0.3.47
- Updated built-in catalog (`v0.7.47`) and universal DLL bundle for **VI CBBE v1.4.0** and standalone **Salon Plus v0.1.0**.

---

## BBC Mods v0.7.46 + BBC Mod Manager v0.3.46 — Patch Notes

### VISF — VI Sex Framework (WIP) v0.1.15 (`bbc_mods.dll`)
- **Fixed Flirted Women & Companions Continuing to Follow After "Send Home":**
  - Replaced legacy `clear_ped_tasks_immediately_locked` (`0x04AA_4B50`, a `CVehicle` no-op on peds) in `bootycall.rs` with the real `TASK::CLEAR_PED_TASKS_IMMEDIATELY` (`0x01C9_7670`) + `TASK::CLEAR_PED_TASKS` (`0x044F_75D0`) so active `CTaskFollowLeaderInFormation` follow tasks are actually cleared on dismissal.
  - Added `unconfigure_companion_ped_locked` to reverse `configure_companion_ped_locked` on dismissal (clears `PED_CONFIG_FLAG_PLAYER_ALLY_COMPANION` `222`, clears `BlockNonTemporaryEvents`, and restores each recruited NPC's original `CRelationshipGroup`).
  - Fixed `cleanup_all_locked` on `Phase::Dismissing` and added `CPedGroup` retry verification during dismissal so flirting with a second woman right after sending the first home (or dismissing inside a nightclub) never leaves orphaned followers stuck in your group; `flirt.rs` also skips peds currently being dismissed.
- **NEW — `Dismiss All Followers` Option (Pause Menu → Mod Settings → Intimacy):**
  - Added a one-shot **Dismiss All Followers** action under **Pause Menu → Mod Settings → Intimacy** that immediately dismisses your active companion and removes every non-story NPC follower from the player's `CPedGroup`.

### BBC Mod Manager v0.3.46
- Updated built-in catalog (`v0.7.46`) and universal DLL bundle for **VISF v0.1.15**.

---

## BBC Mods v0.7.45 + BBC Mod Manager v0.3.45 — Patch Notes

### VISF — VI Sex Framework (WIP) v0.1.14 (`bbc_mods.dll`)
- **Fixed Jack of Hearts `[Y] Clock In` Prompt Appearing / Sticking Outside the Club:**
  - Updated Jack of Hearts interior detection (`strip_club.rs` & `flirt.rs`) to match the club's exact live `CInteriorProxy` archetype key (`0xA759_5277_6FFE_DEE3`) and removed the 48 m proximity fallback so the prompt only activates when genuinely inside Jack of Hearts.
  - Fixed prompt ownership handoff between `strip_club` and `escort` (`PROMPT_CLEAR_PENDING` + `was_club_owned`) so native `CUiPrompt` slots `[6..9]` always clear immediately when stepping outside the club, entering a vehicle, or clocking out.

### BBC Mod Manager v0.3.45
- Updated built-in catalog (`v0.7.45`) and universal DLL bundle for **VISF v0.1.14**.

---

## BBC Mods v0.7.44 + BBC Mod Manager v0.3.44 — Patch Notes

### NEW — Lucia Emotes v0.1.0 (`mods/lucia_emotes.dll`)
- **Native 4th Radial Wheel Tab (`WEAPONS | ITEMS | EMOTES | CLOTHES`):** Clones and injects a real native `EMOTES` tab pill directly into `SP_Tabs` between `ITEMS` and `CLOTHES` (cycle with `RB` / `Q`), with full 8-slot radial stick/mouse rotation, frame-synced fade alpha, active tab highlight, and automatic female-only gating (**Lucia**, **Mandy**, **Vicki**, and female swaps — automatically hides on **Jason**).
- **71 Native `anim.rpf` Clips + 12 Starter Solo `.panim` Poses:** Organized across 8 radial slots with custom 128×128 MSAA Scaleform icons — **Twerk (18)**, **Seductive Dance (13)**, **Strip & Tease (17)**, **Floor & Lounge (8)**, **Flirt & Model (15)**, **Custom Poses (12 starter `.panim` + drop-in `mods/lucia_emotes/poses/` folder)**, **Facial Mood (5 native FaceEngine moods)**, and **Stop Emote**.
- **Native In-Emote `CUiPrompt` Controls & Mod Settings:** Full Keyboard+Mouse and Xbox/DualSense controller support (`LT`/`RT` or `Left`/`Right` to cycle variants on the wheel, `Y`/`E` Next Variant, `X`/`R` Cycle Facial Mood, `B`/`V` or movement to Stop) plus live toggles under **Pause Menu → Mod Settings → Lucia Emotes**.

### BBC Mod Manager v0.3.44
- Added **Lucia Emotes** (`mods/lucia_emotes.dll` + 12 starter `.panim` poses in `mods/lucia_emotes/poses/`) as its own selectable plugin mod in BBC Mod Manager (strictly additive pose extraction so user-added `.panim` poses are never overwritten or deleted on update/restore).

---

## BBC Mods v0.7.43 + BBC Mod Manager v0.3.43 — Patch Notes

### Undress, Character Swap & Wardrobe v1.0.4 (`bbc_mods.dll`)
- **Fixed Ped-Switch / Reload Null-Pointer Crash (`0xc0000005` at `+0x23cce3d`, #49):**
  - **Per-Session Preload Deduplication:** Added per-session loaded guards for Mandy's nude pack (`3a60010`), Vicki's genital pack (`42a1010`), and Lucia's own look files (reset cleanly on session start/reload), stopping repeated 18-look preload loops and `COutfitRequest` handle leaks on every Jason ↔ Lucia protagonist switch.
  - **Non-Blocking Mid-Gameplay Asset Preloads:** Switched mid-gameplay pack preloads from the blocking spawn-time `LOAD_LOOK` (`+0x5bafa20`) loader to the game's native async `strModelRequest::Request` (`+0x7a0f90`), avoiding mid-frame streaming stalls and synchronous deferred outfit-store teardown (`+0x1db7ca0` → `+0x279f920(1, 1)`).
  - **Outfit Dependency Double-Remove Guard:** Added an entry check on `COutfitDepModule::Remove` (`+0x23cccf0`) using the module's read-locked `IsSlotAllocated` (`+0x23cd160`) to safely skip already-freed slots instead of dereferencing `NULL` at `+0x23cce3d`.

### BBC Mod Manager v0.3.43
- Updated built-in catalog (`v0.7.43`) and universal DLL bundle for **Undress, Character Swap & Wardrobe v1.0.4**.

---

## BBC Mods v0.7.42 + BBC Mod Manager v0.3.42 — Patch Notes

### VISF — VI Sex Framework (WIP) v0.1.13 (`bbc_mods.dll`)
- **NEW — Native Jack of Hearts Strip Club Job (Lucia, Mandy & Vicki):**
  - **Clock-In & Outfit Choice:** Walk inside **Jack of Hearts** as Lucia (including Character-Swapped Mandy & Vicki) to clock in via a native 3-choice modal (**Put on Work Outfit** / **Keep Current Outfit** / **Not Now**), automatically clearing ambient stage pole dancers for the shift and restoring your original outfit cleanly on clock-out.
  - **Solid Standable & Jumpable Stage Unlock:** Hooked `IsJumpOrClimbBlocked`, `IsPosInRestrictedClimbZone`, and `ProcessPedBlockingVolumePushOut` (`0x00BF_8E50`) and cleared the stage `VolumeLock` jump/climb restriction bits while on shift so you can freely climb, jump, stand, and walk across the main club stage with zero slippery push-out.
  - **Exact Brass Pole Snapping & 9 Grounded Native Pole Moves:** Probes and caches the real physical brass pole cylinders (`<= 0.060 m` radius) and exact stage deck surface height, selects an open-deck approach yaw from any starting angle, and runs 9 grounded native flat-stage pole loops (`[Y / E]` Dance / Next Move, `[X / G]` Strip Top → Strip Naked → Restore, `[B]` Stop) with zero floating or floor clipping.
  - **Off-Stage Patrons & Native 3D Flying Cash Tips:** Nearby male patrons gather around the perimeter of the stage (staying off the stage deck), cheer, trigger the game's native 3D `anm_paper` cash-throw particle effects, and credit real persisted cash tips straight into Lucia's wallet.
  - **Private Dances & VISF Happy Endings in Real 2F VIP Booths:** Approach a patron on shift to offer a **Private Dance** via native choice modal, triggering an immersive fade-to-black teleport to a real Jack of Hearts 2F VIP booth (with seated patron, native lap-dance loop, optional **Happy Ending** upsell jumping straight into a full VISF paired scene, and a clean **`Leave Private Booth`** fade-back return to where you were last standing).
- **Car Sex Refinements (Front Seat, Backseat & Car Hood):**
  - **Proper Car Hood Placement:** Fixed `CarHood` positioning so Lucia aligns cleanly on top of the vehicle hood instead of floating or clipping through the grille/engine bay.
  - **Seated Driver & Cabin Roof / Backseat Clearance:** Re-calibrated driver seating and per-vehicle ceiling/windshield/backseat clearance so heads and limbs stay cleanly inside smaller cabins and backseats.

### BBC Mod Manager v0.3.42
- Updated built-in catalog (`v0.7.42`) and universal DLL bundle for **VISF v0.1.13**.

---

## BBC Mods v0.7.41 + BBC Mod Manager v0.3.41 — Patch Notes

### VISF — VI Sex Framework (WIP) v0.1.12 (`bbc_mods.dll` + `Pester-UI-Patcher.exe`)
- **NEW — Jason ↔ Lucia Mutual Intimacy (Direct In-Person Prompts + WhatUp! Contact):**
  - **Direct In-Person Initiation:** Walk up to live world **Lucia** (as Jason) or **Jason** (as Lucia) in free-roam — inside safehouses, at furniture, or near parked cars/walls — for immediate native **`Use Bed / Couch / Chair / Table / Counter / Wall / Front Seat / Backseat / Truck Bed with Lucia/Jason`** and **`Spend Time With Lucia/Jason`** prompts.
  - **Jason → Lucia Native Contacts & WhatUp!:** Added **Lucia** to Jason's native **Contacts** & **WhatUp!** apps (`CONTACT_LUCIA` portrait + anti-clone live world protagonist adoption so messaging Lucia adopts the live Lucia ped if already in the world instead of spawning a duplicate).
  - **Fixed NPC Protagonist Flashing Clothes Mid-Scene:** Detoured `ReqApply` (`0x1427782F0`) and `APPLY_OUTFIT` (`0x142778520`, chained ahead of Character Swap) to cleanly reject unauthorized external companion-protagonist outfit overwrites on active stripped scene actors while allowing VISF's own atomic strip and post-scene restore requests through — zero flashing clothes and clean outfit restore on exit.
- **NEW — Club & Street Flirting ("Rizz") with Native Rejection Odds & Outdoor Dismissal:**
  - Approach **any adult female NPC** inside Vice City clubs (*Jack of Hearts*, *Delights*, *Boobie's*, *Club 29*, etc.) or out on the streets as Jason for a native **`Flirt`** prompt (`[Y / E]`), opening a native 3-choice modal (**Smooth Talk** / **Ask Her Back to Your Place** / **Never Mind**) with native ambient speech lines and realistic acceptance/rejection odds (higher in clubs than on the street, with temporary per-NPC rejection cooldown).
  - Accepted NPCs are adopted live (protected from population despawn), auto-matched to exact skin-tone nipples, areolas, and whitelisted `fr1` female genitals via a 613-entry female head skin-tone table, follow via native `CPedGroup`, work across all crib furniture, walls, cars, and pickup truck beds, and can now be dismissed **anywhere** (indoors or outdoors via native **`Send <Name> Home`**).
- **NEW — Pester v2 Roster Expansion (50 Unique Women, 0% Rejections + 50 AI Portraits):**
  - Expanded Jason's **Pester** dating app from **20 → 50 unique Vice City women** (**+14 Day Release** `bil_fun` women + **+16 Vice City Club & Nightlife** women, zero duplicates with Fappages, 0% rejections, free `$0` WhatUp! meetups).
  - Updated **`Pester-UI-Patcher.exe` (`v0.2.0`)** and BBC Mod Manager's built-in 1-click **Apply Pester & Fappages UI Patch** to patch **52 unused slots** (**50 photorealistic `512×1024` AI portraits** + custom **Pester** & **Fappages** phone app icons), upgrading cleanly from stock or v1 22-slot installs while preserving `.bbc-orig` backups.

### BBC Mod Manager v0.3.41
- Updated built-in catalog, UI copy, and embedded **`pester-ui-patcher` v0.2.0** (50 AI portraits / 52 slots) for **VISF v0.1.12** (`v0.7.41`).

---

## BBC Mods v0.7.40 + BBC Mod Manager v0.3.40 — Patch Notes

### VI CBBE v1.3.2 (`mods/vi_body.dll` — Native Body Sweat & Glossy Body Oil)
- **Native Body Sweat (`0–100%`, Live Per-Frame — Zero Reload):**
  - Hooked `UpdatePedShaderInstance` (`0x050B_59F0`) + `MarkInstanceBufDirty` (`0x050B_6BD0`) to drive the game's native per-ped sweat shader parameter (`3b316b01 + 0x6C`), activating `MS_PedTransformPreSkinD` vertex-masked sweat and `PS_DeferredPedTexturedNC` Mode 9 anatomical sweat zones & glistening clearcoat sheen without soaking clothes.
  - Updates immediately as you slide `0–100%` and automatically restores natural gameplay sweat & drying at `0%`.
- **Native Body Oil (`0–100%`, Skin-Only Glossy Film):**
  - Injects the game's native Skin Overlay Mode 7 roughness presets (`0x9E0C_FF2E` Upper, `0x8542_9D5C` Lower, and `0x33C3_BE42` Head/Neck at `55%` strength for a seamless neck transition) and hooks `PackMode7Overlays` (`0x00AD_1D90`) to apply retail mirror-gloss roughness (`0x37A5_9AD2_8D73_8CAD`, mean `0.028`) uniformly across skin only (never clothes, hair, or skin albedo) with zero waist or neck seams.
- **Full Native UI & Preset Persistence (Lucia, Mandy, Vicky & Jason):**
  - Added **`Body Sweat`** and **`Body Oil`** sliders (`0–100%`, KB+M & controller) to Safehouse Wardrobe → **`BODY STUDIO`** (`53` female rows) and Pause Menu → **`Mod Settings → Body: Skin & Hair`**, persisted in presets and stackable cleanly together.

### BBC Mod Manager v0.3.40
- Updated built-in catalog and bundled `vi_body.dll` / `VI-Body-Preset-Installer.exe` for **VI CBBE v1.3.2** (`v0.7.40`).

---

## BBC Mods v0.7.39 + BBC Mod Manager v0.3.39 — Patch Notes

### VI CBBE v1.3.1 (`mods/vi_body.dll` — Lucia Steroid Bodybuilder Lv4/Lv5 Normals, Full Female Muscle Sliders & Buff Starter Presets)
- **Native Tier 4 & Tier 5 Bodybuilder Sculpted Normal/Cavity Maps (`0x31266ed5`):**
  - Added **`Ripped / Shredded (Lv4)`** (`0x0B4D_677A`, retail Lucia kit `0x4eec8703`) and **`Bodybuilder / Steroid (Lv5)`** (`0x88B3_7D85`, retail Lucia Chapter 4 *Making Gainz* steroid kit `0x60b2aa8f` with deep muscle cuts & vascularity) to `Skin Normals` in Wardrobe `BODY STUDIO`, Pause Menu → `Mod Settings`, and `NormalTier::Auto`.
  - Works natively on **Lucia** via `LookupFlex31266` tag remap AND on **Mandy & Vicky** via verified static `FlexTex31266` structs while preserving diffuse & areolas 100% (Jason gracefully caps at `SixPackAbs` `0xB81F_A1E0`).
- **Complete Female `BODY STUDIO` Upper-Body Muscle & Mass Sliders (`51` female rows):**
  - Replaced the dead 0-bone `gcmusclebiceps` female row with the active `LOD0_Body_Shapes_Female` channels: **Obliques Muscle**, **Shoulders Muscle**, **Shoulder Width**, **Back / Lats Muscle**, **Back Fullness**, **Neck / Traps**, **Upper Arm Muscle**, **Upper Arm Fullness**, **Forearms Muscle**, and **Forearm Fullness**.
- **2 New Built-In Female Bodybuilder Starter Presets** (`starter-presets/`, usable immediately on Lucia, Mandy, Vicky, and via VI OBody):
  - **`Lucia Steroid Bodybuilder (Lv5)`** — exact retail Chapter 4 *Making Gainz* Level 5 steroid morphs (`0x60b2aa8f`) + `Bodybuilder` (`0x88B3_7D85`) vascular normals.
  - **`Female Jacked Bodybuilder`** (Uncapped) — extreme muscular female physique with massive cut quads, broad delts & lats, thick muscular arms, razor-sharp six-pack abs, natural athletic bust, and Lv5 vascularity.

### BBC Mod Manager v0.3.39
- Updated built-in catalog and bundled `vi_body.dll` / `VI-Body-Preset-Installer.exe` for **VI CBBE v1.3.1** (`v0.7.39`).

---

## BBC Mods v0.7.38 + BBC Mod Manager v0.3.38 — Patch Notes

### VI CBBE v1.3.0 (WIP) (`mods/vi_body.dll` — Calf Bone, Native Skin Details & 3D Body Hair + VI OBody)
- **Native Skin Overlays (WIP — Wardrobe `BODY STUDIO` & Pause Menu → `Mod Settings` → `Body: Skin & Hair`):**
  - **Cellulite (`0–100%`):** native in-game lower-body tangent-normal dimpling (`0xA4C3_F474`).
  - **Stretchmarks (`0–100%` + Area):** native pure-normal stretchmarks (`Hips & Thighs`, `Hips & Butt`, `Full Body`).
  - **Tanlines & Sunburn (`0–100%` + 5 Styles):** `Bikini`, `Halter Bikini`, `Tank & Shorts`, `Crop & Bikini`, and `Sunburn Bikini`, dynamically calibrated at runtime against each character's real `CSkinTone` and the game's `skinalbedolut` 3D LUT so tanlines render warm golden-bronze across Mandy, Vicky, Lucia, and Jason without altering native Mode 5 nipples/areolae.
- **Native 3D Strand Body Hair (WIP):**
  - **Pubic Hair** (`Default`, `Shaved`, `Light`, `Natural`, `Full Bush`) and **Armpit Hair** (`Default`, `Shaved`, `Stubble`, `Light`, `Regular`, `Thick`) with **22 native hair colors**, live `ResolveStrandHair` overrides, and `lod_presets` thickness scaling.
- **Calf Hyper Bone & Lower-Body Fixes:**
  - Added `BM_L/R_Calf` radial bone scaling (`Calf Hyper Bone`) with child propagation & `GM_L01_*_Calf*` garment refit, uncapped `gcweightcalf`/`gcmusclecalf`, and lower-body normal-tier refresh fixes.
- **Full Compatibility Preserved:** includes **VI OBody** (`v1.2.0` real-time NPC body switcher & world auto-distribution) and **Jason Wardrobe Body Studio (WIP)** (`v1.1.0`).

### BBC Mod Manager v0.3.38
- Updated built-in catalog and bundled `vi_body.dll` / `VI-Body-Preset-Installer.exe` for **VI CBBE v1.3.0 (WIP)** (`v0.7.38`).

---

## BBC Mods v0.7.37 + BBC Mod Manager v0.3.37 — Patch Notes

### Mod Settings v0.2.3 (`xinput1_4.dll` + `bbc_mods.dll`) — **LARP v1.4+ & Native PC Settings Pause Menu Coexistence Fix**
- **Full Pause Menu & Settings Screen Coexistence (`Settings`, `Settings PC`, and `Mod Settings`):**
  - Generalized external detour chaining in `bbc_mods.dll` so BBC cleanly chains ahead of **any** committed-executable host or plugin detour (`E9 rel32` relays/trampolines/`callhook` thunks, 14-byte `FF 25 00 00 00 00 <u64>`, and 12-byte `48 B8 <u64> FF E0`) across **all 4** pause/settings detours (`CText::Get` `0x0375_D280`, `PopulateCategories` `0x023A_5590`, `PopulateCategorySettings` `0x0239_D470`, `OnUpdate` `0x023A_5BF0`) and **all 4** pause/settings vtable slots (`0x062F_6DA8`, `0x062F_6DB0`, `0x0658_E8D0`, `0x061B_3240`).
  - Tightened the legacy compiled-in mod guard in `xinput1_4.dll` and `self_bootstrap.rs` to require all 4 legacy BBC markers simultaneously (`0x023A_5590` + the 3 BBC vtable slots), so LARP builds that hook `0x023A_5590` for native PC Settings tabs no longer false-skip BBC Mods.
  - Moved BBC Mods' native Settings GXT hash namespace from `0xBEBE_xxxx` to **`0xBEBD_xxxx`** to guarantee zero hash collision with hosts using `0xBEBE_xxxx` for native PC Settings tabs.
  - Detects LarpCity v1.4+'s native **`Settings PC`** (`0x5386_0577`) sidebar entry and places **`Mod Settings`** cleanly right below it (`Settings` → `Settings PC` → `Mod Settings`).
  - Verified live onscreen on **LarpCity `v1.4-rc.1` (`5bbbfdb6`)** with all Mod Settings tabs opening cleanly alongside `Settings` and `Settings PC`.

### BBC Mod Manager v0.3.37
- Updated built-in catalog for **Mod Settings v0.2.3** (`v0.7.37`).

---

## BBC Mods v0.7.36 + BBC Mod Manager v0.3.36 — Patch Notes

### Chainsaw Weapon (WIP) v0.1.5 (`mods/chainsaw.dll` — DualSense Support, Adaptive Triggers & USB HD Haptics, PR #38 by @Bd105)
- **Native PlayStation DualSense & DualShock Trigger Input (`R2` / `L2`):**
  - Pre-samples `CControl` attack/aim before vanilla melee suppression and adds a soft-verified `ioPad::ApplyEffects` detour (`0x00C1_6250`) to read analog `R2` (`+0x4C`) and `L2` (`+0x48`) directly when VODKA/LARP routes PlayStation controllers over HID.
- **DualSense Adaptive Triggers (`L2` / `R2`):**
  - Submits verified in-image `ioEffect` states (`Off`, `Feedback`, `Vibration`, `Slope`) for pull-start cranking, progressive idle `Slope` tension, RPM-scaled `Vibration` (`24–51 Hz`) during revving and `L2 + R2` wide sweeps, heavy `19 Hz` bogged resistance while cutting flesh, and `40–42 Hz` chatter when grinding vehicle metal — releasing cleanly on pause, unequip, or toggle-off.
- **48 kHz DualSense USB HD Haptic Feedback:**
  - Adds a dedicated WASAPI shared-mode `chainsaw-haptics` thread targeting the 4-channel USB DualSense endpoint (`channels 3 & 4` voice-coil actuators only, keeping speaker `channels 1 & 2` silent) with physically modeled starter-cord pawl ratchets, ignition bark, 2-stroke firing pulses, wide-sweep stereo grip panning, flesh/metal bite grit, and a 95 ms dismemberment recoil kick. Automatically defers standard `set_pad_shake` rumble while USB HD haptics are active (keeping standard rumble on Xbox, DualShock 4, and Bluetooth).
- **Pause Menu → `Mod Settings` → `Chainsaw`:**
  - Added **DualSense HD Haptics** (`Off`, `Low`, `Medium` [default], `High`) and **DualSense Adaptive Triggers** (`On` [default] / `Off`), and updated help text to list `R2 / RT / LMB` and `L2+R2 / LT+RT / RMB+LMB`.

### Mod Settings & VISF (`bbc_mods.dll` — PR #31 by @Bd105)
- **Device-Filtered Intimacy Keybinds:** Added a session-only **Show Keybinds** (`Keyboard & Mouse` / `Controller`) selector at the top of **Pause Menu → Mod Settings → Intimacy** so only the selected device's keybinds are listed at once.

### BBC Mod Manager v0.3.36
- Updated built-in catalog (`v0.7.36`) for **Chainsaw Weapon (WIP) v0.1.5** (including the **DualSense Adaptive Triggers** toggle).

---

## BBC Mods v0.7.35 + BBC Mod Manager v0.3.35 — Patch Notes

### Car Trunk Wardrobe v1.0.0 (`mods/car_wardrobe.dll`) — **NEW Native Car Trunk Wardrobe**
- **Native 3D Floating Trunk Button Prompt:**
  - Stand behind your **Personal Vehicle** OR the **last vehicle you drove** (while stationary) to see the game's native 3D floating **`Wardrobe`** prompt (`INPUT_CONTEXT_X` on `CWorldPromptManager`), positioned right alongside your vehicle's native trunk prompts and working seamlessly on **Keyboard/Mouse, Xbox, and DualSense**.
- **Opens the game's Real Safehouse Wardrobe Natively:**
  - Pressing the prompt launches Rockstar's actual Safehouse Wardrobe controller (`08d17348:0x167c57` `IWardrobe::Open` on `5b5eeffe`'s live `type=0x1bff` singleton) right at the back of your car for both **Jason** and **Lucia** (including Character-Swapped **Mandy** & **Vicki**).
  - Full native Safehouse Wardrobe UI, camera, color swatches, savegame persistence, **VI CBBE `BODY STUDIO`** (live 3D sliders & presets + **`OUTFITS → Naked`**), and the **`Mandy and Vicki`** tab all work out of the box.
- **Instant Opening via Native Background Pre-Warming:**
  - Mirrors Rockstar's safehouse preloader (`08d17348:0x855125`) by pre-calling `IWardrobe::RequestAssets(true)` and pre-loading the active protagonist's `type=0xd79` catalog in the background once settled in freeroam (GC-rooted via `AllocScriptObject`, keeping `m_ownsCatalog = 0` so it stays cached across opens and automatically refreshes when switching Jason ↔ Lucia) — making opening the trunk wardrobe instant instead of waiting ~5–10 seconds.
- **Pause Menu → `Mod Settings` → `Car Trunk Wardrobe`:**
  - Toggle `Car Trunk Wardrobe` on or off live in-game or in **BBC Mod Manager** (persisted via `car_wardrobe.enabled` in `mods.ini`).

### BBC Mod Manager v0.3.35
- Bundled **`mods/car_wardrobe.dll` (Car Trunk Wardrobe v1.0.0)** into the universal release package, auto-update detector, Restore DLL cleanup, and built-in catalog (`v0.7.35`).

---

## BBC Mods v0.7.34 + BBC Mod Manager v0.3.34 — Patch Notes

### VISF — VI Sex Framework (WIP) v0.1.11 (`bbc_mods.dll`) — **[EXTREME WIP] Lucia Street Escort, Stripper Pole & Street Twerk**
> **EXTREME WIP:** This new female-side Street Escort, Stripper Pole Dancing, and Street Twerk section is an early experimental work in progress — it works end-to-end, but still has animation quirks (such as front-seat clipping in smaller cars and pole/street animations still being tuned).

- **Stripper Pole Dancing (EXTREME WIP — Lucia, Mandy & Vicki):**
  - Walk up to real stripper poles (including Lucia's Crosstown apartment pole `nm16_apt1b_lounge_pole_tidy` and strip-club poles) for native `CUiPrompt` controls (**`[Y / E]`** Dance on Pole / Next Move, **`[X / G]`** Strip Top → Strip Naked → Restore Outfit, **`[B]`** Stop Dancing) with VI CBBE & jiggle physics.
- **Street Twerk & Paid Client Pickups (EXTREME WIP):**
  - Press **`T`** (Keyboard) or **`LB + D-Pad Down`** (Controller — *note: if also using VI OBody on controller, rebind OBody's combo under Pause Menu → Mod Settings → OBody: NPC Switcher*) outdoors near a street to twerk and attract a passing male driver (or spawn a persistent client if traffic is empty).
  - The client pulls over, exits, walks up for an Xbox title's native rate negotiation modal (**`$200`** Keep Outfit / **`$350`** Nude / Wave Off), walks back to his driver seat, waits for you to board passenger via **`[Y / E]`** (*Get In Passenger Seat* — zero carjacking via native Taxi/RydeMe passenger flags), and drives you to a secluded spot (or pull over anytime via **`[X / G]`** *Tell Client to Park Here*).
- **Secluded-Spot Car & Street Paid Sessions + Real Cash Payout (EXTREME WIP):**
  - Once parked at the secluded spot, start inside the car (**`[X / G]`** *Front Seat with Client*, **`[B]`** *Backseat / Truck Bed with Client*) **OR** walk out of the car so the client exits and follows you on foot (`CPedGroup`) for paid **Car Hood / Car Trunk / Truck Bed / Car Side**, **Wall**, or open **Street** scenes (**`[Y / E]`**).
  - Completing any secluded-spot scene credits real persisted cash (**`+$200` / `+$350`** via `CInventory::AddItemAutoResolve` + native HUD cash refresh), restores outfits, and sends the client back to his car to drive away.
- **Direct `CPed::Destroy` & `CVehicle::Destroy` Despawn Protection + Car Cabin Clearance Tuning:**
  - Detoured `CPed::Destroy` (`0x14124D700`) and `CVehicle::Destroy` (`0x142363D20`) so ambient traffic clients never despawn mid-scene, and added downward `WorldProbe` roof + sloped-windshield clearance clamping to `CarFront` / `CarRear`.

### BBC Mod Manager v0.3.34
- Updated built-in catalog for **VISF — VI Sex Framework (WIP) v0.1.11** (noting **[EXTREME WIP]** status for Lucia Street Escort, Stripper Pole Dancing & Street Twerk).

---

## BBC Mods v0.7.33 + BBC Mod Manager v0.3.33 — Patch Notes

### VI CBBE v1.2.0 (`mods/vi_body.dll` — VI OBody Native Real-Time NPC Body Switcher & World Auto-Distribution)
- **VI OBody Native Floating NPC Preset Switcher (`O` on Keyboard / `LB + D-Pad Down` on Controller):**
  - Stare directly at any female NPC in free-roam (street NPCs, club/Fappages NPCs, story characters — or yourself when playing as Lucia, Mandy, or Vicki) and press **`O`** or **`LB + D-Pad Down`** to open the game's native translucent floating scrollable CBBE preset window (`generic_dynamic_list`) while keeping the NPC live in 3D right in front of you.
  - Scrolling previews every installed CBBE preset live in real time (`EV_ITEM_FOCUSED`) with native Keyboard, Mouse, Xbox, and DualSense controls; **`A` / `Enter` / Click** commits and closes cleanly, **`B` / `Esc`** cancels and restores her exact original vanilla/pre-preview body shape.
  - Includes **Hold Targeted NPC Still**, `Random Installed CBBE Preset`, `Save Preset For This NPC Model` (persisted in `mods/body_studio/obody.json`), `Switch Target`, and `Vanilla Stock (Reset)`.
- **Optional World Auto-Distribution & Pause Menu → `Mod Settings` → `OBody: NPC Switcher`:**
  - Customize Keyboard Keybind, Controller Combo, Max Stare Range (`6–20 m`), Hold Targeted NPC Still, **World Auto-Distribution (Female NPCs)**, and Clear Saved NPC Models live in-game.
- **Strict Male / Female Preset Isolation Preserved:**
  - Enforced across every OBody preview, per-instance override, saved model assignment, and auto-distribution path alongside Jason Wardrobe Body Studio (WIP).

### BBC Mod Manager v0.3.33
- Updated built-in catalog for **VI CBBE v1.2.0** (adds **VI OBody Real-Time NPC Switcher** & **VI OBody World Auto-Distribution** switches).

---

## BBC Mods v0.7.32 + BBC Mod Manager v0.3.32 — Patch Notes

### Chainsaw Weapon (WIP) v0.1.3 (`mods/chainsaw.dll` — VISF Coexistence Fix)
- **Fixed Chainsaw Skipping All Hooks Alongside VISF `v0.1.10+`:**
  - Added `RVA_QUEUE_DESTROY_OBJECT` (`+0x9EA7E0`) to `chainsaw.dll`'s `check_bytes_or_detoured` allowlist in `verify_all_entries()` so VISF's `CEntity::QueueDestroy` NPC-despawn protection detour (`E9`) no longer triggers a `74/75` prologue mismatch that disabled the Chainsaw mod.

### BBC Mod Manager v0.3.32
- Updated built-in catalog for **Chainsaw Weapon (WIP) v0.1.3**.

---

## BBC Mods v0.7.31 + BBC Mod Manager v0.3.31 — Patch Notes

### Universal Loader (`xinput1_4.dll`) & Mod Settings v0.2.2 (`bbc_mods.dll` — LarpCity v1.4 Compatibility, Fixes #32)
- **Fixed Mods Being Skipped on LarpCity `v1.4-rc.1` (`detected legacy compiled-in mods already active on text lookup`):**
  - LarpCity `v1.4-rc.1` added a native **"Settings PC"** pause-menu row that detours the game's UI text lookup (`0x0375_D280`), which previously tripped the legacy compiled-in `larp.exe` guard in `xinput1_4.dll` and `bbc_mods.dll` self-bootstrap.
  - Switched the legacy compiled-in guard to BBC-exclusive `RVA_BBC_SETTINGS_TABS` (`0x023A_5590`), added verified external `E9 -> FF 25` relay chaining in `bbc_mods.dll`'s detour pool (`larp_loader::detour`), and updated `pause_entries::install` to chain cleanly ahead of LarpCity `v1.4+`'s text-lookup detour so **Settings**, **Mod Settings**, and **Settings PC** all coexist cleanly alongside all drop-in plugins (`vi_body.dll`, `chainsaw.dll`, `custom_radio.dll`).

### BBC Mod Manager v0.3.31
- Updated built-in catalog for **BBC Mods v0.7.31** (**Mod Settings v0.2.2** + LarpCity `v1.4-rc.1` universal loader compatibility).

---

## BBC Mods v0.7.30 + BBC Mod Manager v0.3.30 — Patch Notes

### VI CBBE — Body Studio & Naked Wardrobe v1.1.0 (`mods/vi_body.dll` — Jason WIP)
- **Native Jason Safehouse Wardrobe `BODY STUDIO` & `OUTFITS → Naked` (WIP):**
  - Injects natively into **both** the Xbox title Safehouse Wardrobe catalog roots: Jason (`0x5843_69CB`) and Lucia / Mandy / Vicki (`0xD1F7_F979`).
  - Jason's `BODY STUDIO` tab provides **34 male-only rows** (musculature + male anatomy: penis length/girth/head & scrotum size, skin normal tier, uncapped limits, and in-menu Save/Create/Delete Preset).
  - Native `OUTFITS → Naked` works cleanly on Jason as well as Lucia, Mandy, and Vicki, including equipping Naked and tabbing straight back to `BODY STUDIO` to sculpt live at 60 FPS.
- **Strict Male / Female Preset & Slider Isolation:**
  - Female presets (`Lucia`, `Mandy`, `Vicky`) can no longer appear on or apply to `Jason`, and male presets (`Jason`) can no longer appear on or apply to `Lucia`, `Mandy`, or `Vicky` across Wardrobe `BODY STUDIO`, Pause Menu → `Mod Settings` → `Body Studio`, and `VI-Body-Preset-Installer.exe`.
- **5 Built-In Jason Male Starter Presets** (`Jason Muscular Bulk`, `Jason Shredded Athletic`, `Jason Heavy Brawler`, `Jason Lean Runner`, `Jason Hung Alpha`) bundled alongside the 7 female starter presets (auto-seeded additively without touching existing user presets).

### BBC Mod Manager v0.3.30
- Updated built-in catalog & UI for **VI CBBE v1.1.0** (Lucia, Mandy, Vicki & Jason WIP + HIMBO preset installer support).

---

## BBC Mods v0.7.29 + BBC Mod Manager v0.3.29 — Patch Notes

### BBC Mod Manager v0.3.29 (Mod Auto-Update Fix)
- **Fixed Mod Updates Silently Skipping Outdated Installs (Fixes Body Studio / Chainsaw Missing After Updating):**
  - Previously, `detect_install()` labeled every older universal BBC Mods install (`v0.7.10`, `v0.7.26`, `v0.7.27`, etc.) as `"custom"` (because `universal.previous` was empty), causing `autoUpdateModsIfReady()` and **Check for updates** to silently skip updating the actual DLLs (`bbc_mods.dll`, `mods/vi_body.dll`, `mods/chainsaw.dll`, `mods/custom_radio.dll`) after updating BBC Mod Manager.
  - `detect_install()` now reports outdated universal DLLs or missing bundled plugins (`vi_body.dll`, `chainsaw.dll`, `custom_radio.dll`, and all 14 VISF `.panim` packs including the 5 Lucia packs) as `"outdated"` (`up_to_date = false`) even before the online catalog loads.
  - Auto-update on launch and **Check for updates** now actually download and install the latest mod DLLs onto outdated universal installs when **Auto-update mods** is On.
  - Added a prominent **1-click `"Update Mods to vX.Y.Z"`** banner directly on the **Mods** tab (and on **Settings → Updates**) whenever installed DLLs are behind the latest release, and fixed Step 2 on the **Install** tab so it no longer shows a green checkmark while outdated.
  - Added `mods/vi_body.dll` to **Restore** DLL cleanup.

---

## BBC Mods v0.7.28 + BBC Mod Manager v0.3.28 — Patch Notes

### Undress, Character Swap & Wardrobe v1.0.3 (`bbc_mods.dll`)
- **Fixed Mandy & Vicki Exclusive Outfits Reverting to Vanilla on Restart & Mix-and-Match:**
  - **Tab-Scoped Mix-and-Match Unpinning:** Fixed `pin_has_new_native` and `build_pin_steps` unpinning unrelated slots when mixing Mandy/Vicki items with vanilla clothes (e.g., equipping a vanilla Top while wearing Mandy/Vicki Shorts no longer lets Lucia's underlying vanilla shorts drop the Shorts pin).
  - **Per-Character Persistence (`wardrobe-pins.ini`):** Persists active pinned Mandy/Vicki wardrobe outfits & mix-and-match pieces separately for `[lucia]`, `[mandy]`, and `[vicki]` beside `character-swap.ini`, automatically preloading required packs (`1/2/3`) and atomically re-applying pinned pieces on game restart, save load, character swap, or switching back from Jason (while leaving temporary Undress strips untouched).

### VISF — VI Sex Framework (WIP) v0.1.10 (`bbc_mods.dll` — Fixes [VISF#9](https://github.com/fxceless/VISF/issues/9))
- **Fixed Ambient / Nudist-Beach Scenario NPCs Despawning Mid-Scene:**
  - Detoured the game's `CanPedBeDeleted` (`0x1450C1070`) and `CEntity::QueueDestroy` (`0x1409EA7E0`) to protect active non-player VISF scene and choice-modal partners from `CPedPopulation` / scenario-point recycling without leaking mission-entity slots (protection clears automatically on scene exit/unlock).
  - Preserved native `SLOT_FEMALE_GENITALS` on already-nude ambient beach women instead of stacking a duplicate genital piece on top.

### BBC Mod Manager v0.3.28
- Updated built-in catalog for **Undress, Character Swap & Wardrobe v1.0.3** and **VISF — VI Sex Framework (WIP) v0.1.10**.

---

## BBC Mods v0.7.27 + BBC Mod Manager v0.3.27 — Patch Notes

### Chainsaw Weapon (WIP) v0.1.2 (`chainsaw.dll` — Streaming Crash Fix)
- **Fixed Delayed `0xC0000005` (`+0x3e439b4`) Tiled-Texture Streaming Crash:**
  - Gave `CHAINSAW_ICON_ID` its own dedicated 1-record native tile store (`tile_store.rs`, copying format/page/file from the stock Weapon Wheel template while setting `store.ids[0] = CHAINSAW_ICON_ID` and hooking `DestroyStore` `0x03BD_DC10` via detour chaining) instead of returning a borrowed stock icon record from `FindTiledTexture`.
  - Previously, evicting the chainsaw icon node (`0x145074370` -> `0x1450E2130`) erased the borrowed stock weapon ID instead of `CHAINSAW_ICON_ID`, leaving a dangling node in the global tiled-texture cache that later corrupted streaming queue `0` when unrelated UI/world textures streamed in (e.g. opening the phone).

### Custom Radio & Free Spotify v0.2.6 (`custom_radio.dll` — Phone Music App Label & Chaining Fix)
- **Fixed Phone App Label Showing "Body Studio" Instead of "Music":**
  - Moved the phone app dynamic label IDs (`TXT_APP_NAME` / `TXT_VOLUME_HINT`) out of VI CBBE Body Studio's `0xBEBE_6000..=0xBEBE_60FF` range into `0xBEBE_7000` / `0xBEBE_7040..7041`, and updated `Text::AppName` across all 12 languages to **Music**.
  - Updated `tile_store.rs` to chain `DestroyStore` (`0x03BD_DC10`) via `install_or_chain` so `chainsaw.dll` and `custom_radio.dll` register and chain their dedicated tile stores cleanly in any load order.

### BBC Mod Manager v0.3.27
- Updated built-in catalog for **Chainsaw Weapon (WIP) v0.1.2** and **Custom Radio & Free Spotify v0.2.6**.

---

## BBC Mods v0.7.26 + BBC Mod Manager v0.3.26 — Patch Notes

### BBC Mod Manager v0.3.26 & Custom Radio Station Editor (Fixes #28)
- **Fixed "Edit Radio Stations" Button Failing to Open the Station Editor:**
  - **Direct PowerShell Launch & Focus Fix (`open_radio_editor`):** Launches `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe` directly instead of going through `cmd.exe /C Edit-Radio-Stations.cmd` (eliminating `cmd.exe` path-quoting / `AutoRun` / `PATH` failures and `-WindowStyle Hidden` WPF activation issues), removes the flaky `window.is_focused()` click-drop guard (checking only minimized/hidden state while keeping gamepad background guards intact), logs `stdout`/`stderr` to `custom-radios\tools\editor-last.log`, and surfaces early startup failures directly in the Manager UI.
  - **Instant Editor Startup & Crash Hardening (`radio-editor.ps1`, `Edit-Radio-Stations.cmd`):** Scoped WinGet `yt-dlp.exe`/`ffmpeg.exe` scans strictly to `*yt-dlp*`/`*ffmpeg*` package subdirectories (`-Depth 3`) and deferred the tool check to `ContentRendered` (eliminating the unbounded `WinGet\Packages` crawl that froze startup), bounded auto-folder audio discovery to `-Depth 3` + first match, wrapped the entire script in a top-level `try/catch` with visible error popups + `editor-last.log`, fixed empty `stations.ini` crashes under `Set-StrictMode`, preserved unrecognized `[settings]` keys on save, and forced clean foreground activation in front of BBC Mod Manager.

---

## BBC Mods v0.7.25 + BBC Mod Manager v0.3.25 — Patch Notes

### Chainsaw Weapon (WIP) v0.1.1 (`chainsaw.dll` — FPS Drop Fix)
- **Fixed Severe FPS Drop When Equipping & Revving the Chainsaw:**
  - **Once-Per-Frame Script Tick (`sm_GameClock.frameCount`):** Gated the `RVA_NATIVES_LOCK` unlock hook (`0x0ABB_EF44`) so `tick_script_thread()` runs strictly **once per game frame** (and 10 Hz while paused) instead of 3,000–6,000×/sec (~50–100+ times per frame).
  - **Eliminated `ReadProcessMemory` Kernel Syscalls on Hot Paths:** Switched `rva::rd<T>()` from Windows `ReadProcessMemory` syscalls to pointer-validated direct reads (retaining `ReadProcessMemory` for startup prologue verification and checking `CObject` pool bounds/live-mask before vtable reads), removing hundreds of thousands of per-frame syscalls across ped/vehicle pool scans, skeleton object-matrix rebuilds, and SecMo cloth checks.
  - **XInput, Streaming Cache & Crowd Blood VFX Throttling:** Cached the connected XInput controller slot (re-probing disconnected slots every 500 ms so KB/M never stalls on disconnected-HID enumeration), cached `prop_am_chainsaw_01a` model and `core` PTFX readiness, removed per-frame `Vec` heap allocations in hot paths, and rate-capped overlapping crowd blood PTFX emitters (`>= 85 ms` global cooldown; `250 ms` repeat ticks on already-dismembered corpses) while preserving full limb & head dismemberment.

### BBC Mod Manager v0.3.25
- Updated built-in catalog for **Chainsaw Weapon (WIP) v0.1.1**.

---

## BBC Mods v0.7.24 + BBC Mod Manager v0.3.24 — Patch Notes

### VISF — VI Sex Framework (WIP) v0.1.9 (`bbc_mods.dll` + 5 New Lucia `.panim` Packs)
- **NEW — Playable Lucia Protagonist Support (Role-Decoupled Core & Male NPC Anatomy):**
  - Full playable **Lucia** support alongside **Jason** (Jason's Mandy, Fappages, and Pester flows remain 100% intact): maps `actor0 = Male NPC (mr1)` and `actor1 = Lucia (fr1)` so all **135 paired positions** work seamlessly with Lucia's breast/butt jiggle physics, live **VI CBBE** presets, `lucia_01`/`lucia_02` VOFX moans, and protagonist-aware camera/POV/modal/nudge labels.
  - **Skin-Tone-Matched Male NPC Genitals & 42-Slot Strip:** Expands stripping from 27 → VI CBBE's verified **42-slot `FULL_NAKED_STRIP`** and automatically streams, pins (`flags = 0x22`), whitelists (`0x92f4b557`), and equips skin-tone-matched `mr1` male genitals (`cs_naked_john` Caucasian, `cs_boobie_ike` Deep Brown/Black, `cs_omar_dawoud` Olive/Latino, `cs_bert` Fair/Asian) with full 6-bone erection posing (`MH_C_PenisBase..Tip`) and clean exit restoration.
  - **Character-Swapped Mandy & Vicki Support on Lucia:** Automatically detects Character-Swapped **Mandy** (`0x806B_7D17` / `0x2D33_8191`) and **Vicki** (`0x0E90_6361` / `0x322B_75C7`) on Lucia's model and equips Mandy's exact skin-tone-matched vagina (`0x1EE1_EFB2`) + nipples (`0x768F_20FB`) or Vicki's tanned vagina (`0x0D0F_4C0D`) + chest overlays during VISF scenes.
- **NEW — Lucia's Native Smartphone Apps (Story Contacts, Fappages Men's Edition & Pester Men's Edition):**
  - **6 Story Contacts in Lucia's Contacts & WhatUp!:** *Dre'Quan, Boobie Ike, Brian Heder, Raul Bautista, Cal Hampton, Real Dimez* with character banter, GPS pickup / safehouse walk-up, and clean roster/companion handoff on Jason ↔ Lucia switch.
  - **Fappages Men's Edition (10 Male Escorts)** & **Pester Men's Edition (12 Free Male Dates)** with `CONTACT_LUCIA` on the native Match screen.
- **NEW — Male-to-Female Oral & 5 New Lucia Animation Packs (46 New Positions → 135 Positions Across 14 Packs):**
  - Backwards-compatible `oral_role` (`none` / `female_to_male` / `male_to_female` / `mutual_69`) driving live male head/jaw/tongue tracking toward `FR1_VAGINA_IN_PELVIS` during cunnilingus, facesitting, and 69.
  - Bundled 5 new calibrated female-oriented packs (prioritized first when playing as Lucia, also usable by Jason): `lucia_pleasure_bed` (14), `lucia_femdom_riding` (12), `lucia_furniture_pleasure` (8), `lucia_table_pleasure` (6), and `lucia_wall_pleasure` (6).
- **NEW — All 15 Safehouses, Multi-Floor Interior Arrival & True Native Companion AI:**
  - Mode B safehouse walk-up across all **15 verified the Xbox title safehouse zones** (including multi-floor apartments with live foyer/elevator door detection) plus `WorldProbe` floor-snapping on Mode A pickups.
  - Upgraded companion AI to the game's native **`REL_PLAYER_ALLY`** (`0xA448_EF1C`), **`PED_CONFIG_FLAG_PLAYER_ALLY_COMPANION`** (`222`), and **`SET_BLOCKING_OF_NON_TEMPORARY_EVENTS`** alongside `CPedGroup` so companions stay with you cleanly without fleeing or pulling out phones.

### BBC Mod Manager v0.3.24
- Updated built-in catalog for **VISF v0.1.9-wip** (135 positions / 14 `.panim` packs including all 5 new Lucia packs, automatically installed into `mods\intimacy\packs\`).

---

## BBC Mods v0.7.23 + BBC Mod Manager v0.3.23 — Patch Notes

### VI CBBE v1.0.2 (`vi_body.dll` — Wardrobe Slider Focus Fix & In-Menu Custom Preset Creation)
- **Fixed Wardrobe `BODY STUDIO` Slider Focus Snap-Back:**
  - Removed the whole-list `ItemSource` refresh (`RVA_UI_REFRESH_FIELD` / `RVA_UI_REFRESH_OBJECT` on the entire list) that caused Scaleform to snap highlight/selection back to Row 0 (`Preset`) whenever adjusting a body slider. Dirty rows now update strictly in-place via per-row refresh + `RVA_UI_LIST_CHANGED(index)`.
  - Locked live row capture onto the primary `ItemSource` list, silenced pre-entry label updates so opening `BODY STUDIO` has zero spurious redraw burst, gated background catalog scans against accidental tab exits, and expanded XInput polling to controller slots `0..4` with horizontal-dominant Left Stick filtering.
- **Native In-Menu Save / Create / Delete Preset Buttons:**
  - Added **`Save New Preset (<Character> Preset N)`** (Row 1) and **`Save Preset: <TargetName>`** (Row 2) right at the top of Wardrobe → `BODY STUDIO`, plus **`Delete Custom Preset`** (2-press confirm, custom presets only) at the bottom and **`Save as New Preset`** inside Pause Menu → `Mod Settings` → `Body Studio`.
  - Newly created presets are saved immediately to `mods\body_studio\presets\`, added & selected in the live preset list, auto-assigned to the active character, and confirmed with both row label flash and a native in-game feed toast.

### Custom Radio Updates (Merged on `main`)
- Native scripted conversation ducking during phone calls (Fixes #26), plus community PRs #19, #22, #23, #24, and #25 (Windows output device selection, remember volume, sequential/shuffle/repeat-one local playback modes, resume local track bookmarks, and Proton decoder improvements).

---

## BBC Mods v0.7.22 + BBC Mod Manager v0.3.22 — Patch Notes

### VI CBBE v1.0.1 (`vi_body.dll` — Standalone Nude Anatomy Fix)
- **100% Standalone Nude Pack Streaming & Genital Whitelisting (No VISF Required):**
  - Ported main-thread streaming-safe pack preloading (`0x140C4CE10` + `DefaultLook`/`LoadLook`) and Rockstar `0x92f4b557` genital token whitelisting (`RVA_GET_NUDE_TOKEN` + `RVA_WHITELIST_ADD`) directly into `vi_body.dll`, so **Mandy** (`0x1EE1_EFB2` vagina + `0x768F_20FB` nipples) and **Vicki** (`0x0D0F_4C0D` tanned vagina + `0xC4F3_ABEA` nipples + `0xB6EB_5CA8` areolas + `0xCE4D_EE0E` stage skin) work 100% standalone in `WARDROBE → OUTFITS → Naked` without VISF loaded.
  - Automatically upgrades temporary fallbacks once the character's pack finishes streaming.
- **Documentation & BBC Mod Manager v0.3.22:**
  - Added the 1-click **Mandy Skin & Areola Texture Patch** panel directly to the **VI CBBE** tab inside BBC Mod Manager (in addition to VISF and Undress).
  - Updated **VICBBE**, **BBC Mods**, and **VISF** READMEs to clearly note that **`Mandy-Areola-Patcher.exe`** is required once for **both** VI CBBE and VISF for Mandy's matching chest areolas.

---

## BBC Mods v0.7.21 + BBC Mod Manager v0.3.21 — Patch Notes

### NEW — VI CBBE — Body Studio & Naked Wardrobe v1.0.0 (`vi_body.dll` — Women Only)
- **Women Only Focus (Lucia, Mandy & Vicki — Jason support coming in a future update; standalone repo: [fxceless/VICBBE](https://github.com/fxceless/VICBBE)):**
  - **Native `WARDROBE → BODY STUDIO` Tab:** Real-time 3D body morphing, preset cycling (`Left`/`Right` with instant in-place text & 3D updates), bone sculpting, sculpted skin normal tiers, and per-character auto-load for **Lucia**, **Mandy**, and **Vicky** (including world/VISF NPCs). Works seamlessly on keyboard, mouse, Xbox, and DualSense.
  - **Native `WARDROBE → OUTFITS → Naked` Option:** Appears directly under `Underwear` and `Nightwear` for Lucia, Mandy, and Vicki. Previews 100% nude on hover, strips all 42 clothing, underwear, footwear, headwear, and accessory/jewelry slots atomically while preserving character-matched nipples/areolas/genitals, and stays sticky when switching to `BODY STUDIO` or exiting the Wardrobe.
  - **7-Preset Female Starter Pack Included (`mods\body_studio\presets\`):** `CBBE Curvy Hourglass`, `Bombshell Voluptuous`, `Fit Fantasy Body v3 - Preset` (calibrated from Skyrim CBBE 3BBB), `Vicky Custom`, `Fit Athletic Six-Pack`, `Slim Petite`, and `Thick & Soft Curves` (all Jason presets removed).
  - **NEW — `VI-Body-Preset-Installer.exe`:** Lightweight drag-and-drop Windows tool (included at your launcher root + launchable from BBC Mod Manager) to import any Skyrim **CBBE / 3BA / BHUNP / UNP / OBody** `.xml`, Nexus `.zip`, `.json`, or folder straight into the game — **strictly additive** (preserves all existing installed presets & assignments; live hot-reloads in-game within 200 ms).

### BBC Mod Manager v0.3.21
- Added **VI CBBE — Body Studio & Naked Wardrobe (Women Only) v1.0.0** (`vi_body.dll`) to the built-in catalog with 1-click **Open Preset Installer** and **Open presets folder** buttons.
- Preserves existing user presets and `assignments.json` inside `mods\body_studio\` across mod updates and Restore (strictly additive — never overwrites user body presets).

---

## BBC Mods v0.7.20 + BBC Mod Manager v0.3.20 — Patch Notes

### VISF — VI Sex Framework (WIP) v0.1.8 (`bbc_mods.dll`)
- **NEW — Customizable KB+M & Controller Keybinds (`intimacy-keys.ini` + Pause Menu Sections):**
  - Full hot-reloading keybind system (`intimacy-keys.ini`, ~1.5s live reload) with 4 keyboard presets (`Default`, `TKL / 60%`, `VODKA-Safe`, `VODKA + TKL`), standard/swapped controller presets, and dedicated **`INTIMACY`**, **`CONTROLLER KEYBINDS`**, and **`KEYBOARD & MOUSE KEYBINDS`** sections in **Pause Menu → Mod Settings → Intimacy**.
  - Supports KB+M single keys, 2-input combos (`Ctrl+E`, `Alt+WheelUp`), mouse buttons (`LMB`/`RMB`/`MMB`/`Mouse4`/`Mouse5`), scroll wheel (`WheelUp`/`WheelDown`), optional `kb_move_mod` hold-to-move/rotate, and arbitrary 2-button controller combos (`LB+Y`, `LT+X`, `L3+Y`, plus PlayStation aliases).
- **NEW — Device-Aware Native `CUiPrompt` Keycap Icons & Flag 13 Coexistence:**
  - Reads your active `bindings.ini` (VODKA) / `controls.ini` (LARP) at runtime so crib prompts (**`Spend Time With <Name>`** / **`Send <Name> Home`**) render genuine native keycap icons (`(Ctrl) (E)`, `(Ctrl) (R)`, `(F)`, `(Space)`) with zero fake bracket text, automatically switching live between KB+M keycaps and controller icons as you switch devices.
  - Uses the game's native `FLAG_ALLOW_CONCURRENT_MODES` (bit 13) + `CUiPrompt+0xC7A` slot masks so simultaneous crib prompts sharing a modifier coexist cleanly while evicting vanilla conflicts.
- **NEW — In-Scene Gameplay Control Lock & Active-Device Crib Modifier Suppression:**
  - Hooks `CControlMgr::UpdateIdleCheck()` to cleanly suppress gameplay controls during active scenes (keeping Start/Esc pause reachable) and suppress only the active device's crib combo modifiers near a partner.

### BBC Mod Manager v0.3.20
- **NEW — VISF Keybinds Editor (KB+M & Controller Tabs):**
  - Click any action to capture keys, `Ctrl`/`Shift`/`Alt` combos, mouse buttons, scroll wheel, or live controller single/combo binds directly in BBC Mod Manager, with 1-click presets and automatic `intimacy-keys.ini` live hot-reload.
  - Reads your active `bindings.ini` (supporting both flat and nested `paths` in VODKA's `launcher-config.json`) to validate `Spend Time` and `Send Home` binds against native in-game keycap icons.

---

## BBC Mods v0.7.19 + BBC Mod Manager v0.3.19 — Patch Notes

### NEW — Chainsaw Weapon (WIP) v0.1.0 (`chainsaw.dll`)
- **Native Playable Gas Chainsaw on the Weapon Wheel:**
  - Adds a standalone **Chainsaw** (`prop_am_chainsaw_01a`) into the game's native **Weapon Wheel** (**Melee wedge** by default, coexisting right alongside your **Hunting Knife** without replacing it) with a custom **256×256 Weapon Wheel icon** and native **`"Chainsaw"`** text label.
  - Self-contained single plugin DLL (`mods\chainsaw.dll` on VODKA / `bin\mods\chainsaw.dll` on LARP) with embedded Vice City 2-stroke audio (**pull-start**, **idle**, **rev**) and custom icon — no extra files to extract (optional `.wav` overrides still supported in `mods\chainsaw_sfx\`).
- **Two-Handed Stance, Pull-Start & Attacks (Controller & KB+M):**
  - **Pull-Start Crank:** Automatically cranks the starter cord when equipped.
  - **Hold `RT` / `LMB`:** Revs up and cuts with a stationary combo swing or continuous forward chainsaw thrust while moving.
  - **Hold `LT + RT` / `RMB + LMB`:** Wide horizontal chainsaw crowd sweep.
  - **Crouch & Cloth Compatibility:** Tracks crouching cleanly without oscillation, switches player shirt cloth (`CAnimDirectorComponentSecMo`) to pure GPU skinned mode while equipped so sleeves follow the two-handed IK arms instead of hanging down, and suppresses vanilla throw/melee prompts cleanly even with **Classic Mode → Free Combat** enabled.
- **native in-game Gore, Dismemberment, VFX & Rumble:**
  - Probes live victim limb/head bones against the spinning 52.3 cm guide bar, triggering native in-game `APPLY_DAMAGE_TO_PED`, limb dismemberment (`CDismembermentMgr`), head decapitation, arterial blood sprays, metal vehicle sparks, 2-stroke exhaust puffs, and native controller rumble.
- **Live Mod Settings (`Pause Menu → Mod Settings → Chainsaw`) & BBC Mod Manager:**
  - Toggle **Chainsaw Weapon**, **Auto-Grant to Weapon Wheel**, **Blood & Spark VFX**, **Controller Rumble**, **2-Stroke Engine Volume**, **Weapon Wheel Slot**, **Weapon Wheel Wedge** (Melee / Longarm), or **Equip Chainsaw Now** live in-game.
- **Live-verified in-game** on **VODKA v0.7.0** (`75/75` engine RVAs verified, `4/4` core hooks + `2/2` cloth hooks + custom Weapon Wheel icon, clean Melee wedge coexistence with Hunting Knife, pull-start/idle/rev audio, two-handed cutting, and zero `RT Throw` conflicts with Classic Mode).
- **Honest WIP Note:** Minor pinching on one arm during the two-handed hold is still being refined and will be polished in a follow-up update.

### BBC Mod Manager v0.3.19
- Added **Chainsaw Weapon (WIP) v0.1.0** (`chainsaw.dll`) to the built-in catalog (`mods.ini` toggles for Chainsaw Weapon, Auto-Grant, Blood & Spark VFX, and Controller Rumble), universal installer verification, and clean **Restore** removal for both **VODKA** and **LARP**.

---

## BBC Mods v0.7.18 + BBC Mod Manager v0.3.18 — Patch Notes

### Custom Radio & Free Spotify v0.2.5 (`custom_radio.dll` — PR #17 by @Elenedeath)
- **NEW — Native Radio App on Jason's Smartphone:**
  - Adds a **Radio** tile to Jason's phone home screen whenever Custom Radio is enabled, chaining cleanly onto VISF's phone and icon hooks so **Pester**, **Fappages**, and **Weather** continue working normally.
  - Opens a full-screen player (`phone_player_screen.rbf` swapped strictly in memory when opening Radio — zero game files modified) displaying cover art (Spotify album art when available), track title, artist, live progress bar, and native prompts (**A** Play/Pause, **D-Pad Left/Right** Track, **D-Pad Up/Down** Station, **R3** Volume with live %, **B** Back to Home Screen).
  - Stations picked from the phone retain priority over nearby world radio sets.
- **NEW — Headphones On Foot Flow:**
  - On foot, Play/Pause (in the phone Radio app or **RB + D-Pad Down**) toggles **Headphones (Play On Foot)** directly, and exiting a vehicle whose radio took over with a stock station (or off) restores the station that was playing on foot.
  - On world radio sets, custom now-playing info only shows on the active custom station and never overwrites stock stations.
- **NEW — Native Help Text Notifications (`FeedsRoot.HelpFeed`):**
  - Displays native in-game help text boxes for Headphones on/off (with RB chord hints), volume changes after **RB + R3**, and new track titles/artists on foot and in vehicles — automatically waiting for the game's own help texts instead of overwriting them.
  - Added 4 individual toggles (**Track / Volume Notifications On Foot / In Vehicles**, all on by default) in **Mod Settings**, `stations.ini`, and `Edit-Radio-Stations.cmd`.
- **NEW — 12 In-Game Languages:**
  - Automatically follows the game's live language setting (`en`, `fr`, `de`, `it`, `es`, `es-mx`, `pt`, `ru`, `pl`, `ko`, `zh-hans`, `zh-hant`) across phone app name/prompts, Radio Wheel lines, and native help texts.
- **Fixes:**
  - Fixed Radio Wheel text cache when stepping volume twice while the wheel was closed, and chained icon hooks (`FindTiledTexture` / `LoadTiledImage`) cleanly onto VISF's detours.

### Mod Settings v0.2.1 (`bbc_mods.dll` — PR #18 by @Elenedeath)
- **Fixed Mod Settings Tab Names:** Each tab now displays its own mod's name (Undress, Classic Mode, First Person, VISF, Custom Radio) instead of repeating the stock first Settings tab name (`"DISPLAY"` / localized equivalent).
- **Fixed Row Order:** Mod Settings rows now appear in exact registration order instead of reversed (last-registered first).
- **Fixed Opening Stock Settings After Mod Settings:** Opening the game's stock **Settings** right after **Mod Settings** now clears the reused Settings screen marker (`native_screen::request_stock`) so stock Settings shows its own content cleanly.

### VISF — VI Sex Framework (WIP) v0.1.7 (`bbc_mods.dll` + 9 Bundled Packs / 89 Positions)
- **NEW — Real Crib Furniture Interactions (`Use Bed / Couch / Chair / Table / Counter with <Name>`):**
  - Scans the game's live visible `CObjectPool` (`0x0ABB_E2E8`) and `CBuildingPool` (`0x0A9E_C938`) against a verified 506-model the Xbox title furniture catalog extracted from `levels.rpf` (`am_*` furniture libraries + `ky_interiors` safehouse MLOs, including Jason's Key Lento Safehouse and Mandy's house).
  - Validates exact mattress, seat-cushion, tabletop, and concave kitchen-counter lip surfaces with native synchronous `WorldProbe` raycasts (`0x2084`) and shows context-specific native in-game `CUiPrompt`s on `[Y / E]`, temporarily hiding base standing crib prompts while active.
- **NEW — Public & Alley Walls Anywhere in Leonida (`Use Wall with <Name>`):**
  - Walk up to any real vertical wall anywhere in Leonida (alleys, building exteriors, interiors) with a following companion for **`[Y / E]` Use Wall with `<Name>`**, validated via a 5-ray vertical (knee/waist/chest) + lateral (`±0.35 m`) `WorldProbe` plane check + `0.85 m` front clearance check that rejects curbs, fences, railings, poles, and trees.
- **NEW — Parked Car Sex & Open Pickup Truck Beds (`Use Front Seat / Backseat / Truck Bed / Car Hood / Car Trunk / Car Side with <Name>`):**
  - **Zero Enter/Exit Vehicle Conflict:** All car prompts bind to **`[X / G]`** (`Use Front Seat` / `Use Car Hood` / `Use Car Trunk` / `Use Car Side`) and **`[B]`** (`Use Backseat` / `Use Truck Bed`), keeping **`[Y]`** 100% free to enter and exit vehicles cleanly.
  - **Real Seat Count & Open Pickup Truck Beds:** Reads real `CVehicle::GetNumSeats` (`0x1450E1770`) and probes rear vehicle decks via dual downward `WorldProbe` rays so open-bed pickup trucks automatically offer **`Use Truck Bed with <Name>`** right on top of the pickup bed (using full Bed poses, from inside the cab OR on foot at the rear tailgate), while closed sedans/SUVs/vans offer **`Use Backseat with <Name>`** and 2-seat coupes offer Front Seat only.
  - **100%-Seated Car Cabin Posture Calibration:** Automated FK posture gate forbids standing animations inside cars; all 16 `car_front` & `car_rear` stages lock Jason's pelvis squarely on top of the front passenger seat cushion (zero steering-wheel / roof / cushion clipping) and freeze the parked `CVehicle` for the duration of the scene.
  - **Exterior Parked Cars:** Casts horizontal inward `WorldProbe` rays at waist/hood-lip height to hit the actual metal doors, hood, and trunk (bypassing mirror & bumper OBB overhang) for flush leaning contact.
- **NEW — 7 New Bundled `.panim` Packs (70 New Positions → 89 Positions Across 9 Packs Total):**
  - `crib_bed_extra` (10), `crib_couch` (10), `crib_chair` (10), `crib_table` (12), `public_wall` (12), `car_front` (8 seated), `car_rear` (8 seated) — bundled automatically via **BBC Mod Manager v0.3.18** (which now verifies all 9 packs are present on install/update).
- **Safe Separated Exits & Companion Follow Stability:**
  - Computes grounded, mutually separated exit spots (`>= 0.90 m` clear of walls/cars/furniture and `>= 0.85 m` apart) restored before re-enabling ped collision on exit, clears stale free-roam AI tasks at `tid == 0`, waits for `EntityCmd::Unlock` before re-joining `CPedGroup`, and self-heals group membership if dropped.
- **Live-verified in-game** on **VODKA** across all companions (Mandy, Fappages escorts, Pester dates): Crib Bed/Couch/Chair/Table/Counter, Public Walls, Car Front Seat, Car Backseat, Pickup Truck Bed, Car Side, Car Hood/Trunk, and clean separated exits.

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
- **NEW — Pester (native in-game Dating App / Tinder Parody, `app_dating` / `UiDatingApp`):**
  - Injects a native **`Pester`** app tile & home screen banner onto Jason's smartphone alongside **Fappages** (`app_news`) and **Mandy Bootycall** (`WhatUp!`), with full keyboard, mouse, and controller support and zero savegame mutation.
  - Curated roster of **20 Vice City women** (17 diverse Vice City Gym & Workout women + 3 Ocean Beach bikini women — *Valeria, Imani, Kira, Chloe, Brianna, Camila, Bailey, Kat, Andy, Priya, Mei, Elena, Nia, Sofia, Gabriela, Skylar, Tasha, Zoe, Monique, Aanya*) with custom photorealistic `512×1024` Vice City profile photos, bios, gym/beach occupations, and verified real Vice City pickup spots (*Ajax Gym, Venus Fitness, Zenith Gym, Dynamix Fitness, Ocean Beach*).
  - **Native Swipe Deck & Match Flow:** Pressing **Dislike** keeps everyone in the deck and wraps smoothly back around (`(cur + 1) % 20`) so a misclick never loses anyone; pressing **Like** transitions natively into the game's **"IT'S A MATCH!"** screen (`SCRN_App_Dating_Match`) displaying Jason's avatar (`CONTACT_JASON`) alongside her photo, with a native **`Message <Name> on WhatUp!`** `CUiPrompt`.
  - **Free (`$0`) WhatUp! Meetup Handoff:** Dispatches her real 3D in-game ped (`model_key` + gym/beach `outfit_id`) to meet at her Vice City gym/beach or walk up to Jason's crib, complete with exact skin-tone-matched nipples, areolas, and whitelisted `FEM_GENITALS`.
- **NEW — Custom Circular Phone App Icons (Pester & Fappages):**
  - Replaced stock placeholder icons with custom 128×128 glossy circular iFruit-style icons: a coral-orange to hot-pink **Tinder flame** for **Pester** and a Vice City neon-magenta/violet **`"FP"` + heart** badge for **Fappages** (used on both the home screen tile and inside Fappages listings/articles).
- **NEW — 1-Click Pester & Fappages UI Art Patcher & Missing-Patch Warnings (BBC Mod Manager v0.3.17 + Standalone `Pester-UI-Patcher.exe`):**
  - BBC Mod Manager automatically detects whether your the Xbox title `data\ttdb\ui\ttdb_ui.ttpf` has been patched yet — **never auto-applying without permission**, instead showing a clear clickable warning bar on both the **Mods** and **Install** tabs (plus a prompt when enabling VISF or clicking **Play** while unpatched). Clicking the warning jumps directly to **Mods → VISF → Pester & Fappages UI Art Patch**, or clicking **Apply Now** applies the patch directly from the warning message in ~0.4 seconds.
  - Added 1-click **Apply Pester & Fappages UI Patch** and **Restore Original UI Archive** right inside **BBC Mod Manager → Mods → VISF** (auto-detects your the Xbox title folder from `launcher-config.json` on VODKA or `game-dir.txt` on LARP), plus standalone **`Pester-UI-Patcher.exe`**.
  - Patches ONLY 22 unused dedicated-chunk slots in `data\ttdb\ui\ttdb_ui.ttpf` in ~0.4 seconds, automatically saves a `ttdb_ui.ttpf.bbc-orig` backup, verifies the patched output, and redistributes zero copyrighted Rockstar game files.
- **Live-verified in-game** on **VODKA** (`36/36 hooks placed`, both custom phone home screen icons, all 20 Pester AI portraits, swipe deck + infinite Dislike loop, Match screen, free WhatUp! handoff, 3D ped arrival, and safehouse intimacy scene).

### Honest Limitations (VISF WIP)
- **One-time UI Art Patch required for custom Pester portraits & icons:** Without running **Apply Pester & Fappages UI Patch** (in BBC Mod Manager or `Pester-UI-Patcher.exe`), Pester and Fappages still function without crashing, but show stock unused icons and stock card-back placeholders.
- **Free-roam Jason only:** Pester, Fappages, and Mandy Bootycall stay hidden during active missions and while playing as Lucia.
- **Non-persistent match history:** Pester matches and swipe position reset on game restart / save reload by design (zero savegame mutation).
- **Shared intimate audio & text-only WhatUp! replies:** Pester dates spawn their real 3D the Xbox title ped models/outfits with skin-tone-matched anatomy; in-scene audio uses VISF's shared native VOFX voice pool and WhatUp! meetups are text-only.
- **One active companion at a time & WIP multi-mod notice:** Send your current partner home (or start a new chat) to switch companions; if you hit glitches alongside other mods, disable other mods while using VISF.

### Included Mods
- **Mod Settings** v0.2.1 (`Pause Menu → Mod Settings`)
- **Custom Radio & Free Spotify** v0.2.5 (`custom_radio.dll`)
- **Undress, Character Swap & Wardrobe** v1.0.2 (`bbc_mods.dll`) + **Mandy Skin & Areola Texture Patcher**
- **Classic Mode** v0.2.3 (`bbc_mods.dll`)
- **First Person** v0.1.1 (`bbc_mods.dll`)
- **Chainsaw Weapon (WIP)** v0.1.0 (`chainsaw.dll`)
- **VISF — VI Sex Framework (WIP)** v0.1.7 (`bbc_mods.dll` + Crib Furniture + Public Walls + Car Sex / Pickup Truck Bed + Pester + Fappages + Mandy + 89 bundled `.panim` animations across 9 packs, opt-in)

### Downloads
- **`BBC-Mod-Manager.exe`** (v0.3.19) — 1-click installer (now installs & verifies `chainsaw.dll` plus all 9 bundled VISF animation packs), mod switcher, **Pester & Fappages UI Art Patcher** (with clickable unpatched warnings & direct Apply Now), **Mandy Skin & Areola Texture Patcher**, VODKA & LARP support & 1-click switcher, LARP updater & auto-updater (recommended).
- **`Pester-UI-Patcher.exe`** — Standalone 1-click Pester & Fappages UI Art Patcher (20 AI portraits + custom Pester & Fappages phone icons).
- **`Mandy-Areola-Patcher.exe`** — Standalone 1-click Mandy Skin & Areola Texture Patcher.
- **`bbc-mods-universal-0.7.19.zip`** — Universal DLL package (`bin/xinput1_4.dll`, `bin/bbc_mods.dll`, `bin/mods/custom_radio.dll`, `bin/mods/chainsaw.dll`, all 9 `mods/intimacy/packs/*`, Custom Radio tools, and `PATCH-NOTES.txt`) for VODKA v0.6.3–v0.7.0+ and LARP v1.2.2+.
- **`PATCH-NOTES.txt`** — Full patch notes for this release.
- **`catalog.json`** — Update manifest used automatically by BBC Mod Manager.
