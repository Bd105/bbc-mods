<p align="center">
  <img src="assets/bbc-mods-logo-gold-transparent.png" alt="BBC Mods logo" width="200">
</p>

# bbc-mods

In-game pause-menu **Mod Settings**, gameplay mods, a universal DLL mod loader, and **BBC Mod Manager** for **LRP** and **VDA**.

# Attach your log files when reporting a bug

**Vague bug reports without logs will be closed and locked automatically.** If that happens, open a new issue with your logs, launcher name and version, BBC Mods version, and the exact steps that caused the problem.

1. **Save your logs before restarting.** Reproduce the problem, close the game, and copy the files before launching again. BBC Mods overwrites `bbc-mods.log` on startup.
2. **Find the `logs` folder.** On **VDA**, it’s next to `vda.exe`. On **LRP**, it’s next to the `bin` folder.
3. **Include `bbc-mods.log`** and the affected mod’s log, such as `vi-body.log` or `salon-plus.log`. If `bbc-mods.log` is missing, use `bbc-loader.log` or a launcher crash log. For crashes, also include `data\7952987A\crashes.log` if available.
4. **Attach the files to the issue description.** Remove private information first. Drag in the `.log` or `.txt` files, or a `.zip` containing them. Wait for GitHub’s upload link to appear before submitting.

# BBCVIHook replaces VISE and ViceHook

BBC Mods includes [BBCVIHook](https://github.com/Bd105/BBCVIHook), which loads compatible VISE plugins and ViceHook scripts. [Install these mods directly in the BBCVIHook folders](#where-to-put-bbcvihook-mods). You don’t need to install either loader separately.

Because BBCVIHook handles script loading, we support it directly and don’t provide support for standalone installations of VISE or ViceHook.

I’ve experienced harassment and racist abuse from some members of the modding community. I’ve also encountered white supremacist views among some of those members. Those experiences are another reason I don’t support standalone VISE.

**[Kerosene is supported through BBCVIHook](#install-kerosene-with-bbcvihook).** For help with other third-party mods or loaders, contact their authors.

**Updating BBC Mods**

Close the game and open BBC Mod Manager with your existing VDA or LRP folder selected. Under **Settings → Updates**, choose **Check for updates**. Choose **Update Manager** for v0.3.87 and **Update Mods** if the mod pack hasn’t updated automatically. Check that mod support shows **v0.7.87**.

## What's new in v0.7.88

### Intimacy

On controller, on-foot **Spend Time**, furniture, and **Send Home** prompts stay hidden until you hold **left trigger (L2 on DualSense / LT on Xbox)**. They then trigger on a **Triangle face button (Y on Xbox)** tap. Parked-car prompts and keyboard/mouse controls stay the same.

DualSense trigger detection is more responsive: the digital threshold is lowered from **90** to **45**, and left trigger is no longer suppressed while aiming. Stuck **F12** keys are masked until released, and **F12–F24** are ignored for keyboard detection so controller input is not locked out. **Square** works on Fappages and Pester alongside the existing confirm buttons.

Weapons holster when an intimacy scene starts and ends. **Left bumper (L1 / LB)** and **right bumper (R1 / RB)** stay suppressed until those buttons are released, plus **150 ms**, so exiting does not draw a gun.

### Car Trunk Wardrobe

The trunk prompt stays visible as **Wardrobe (Hold)**. Opening the wardrobe now needs a **450 ms** hold, so a quick tap while stowing items no longer opens it.

### Custom Radio

Custom Radio now polls DualSense **ioPad 0–4** and merges that input with XInput. The Radio Wheel, bumper chords, and Phone Radio app work on a USB DualSense controller.

## What's new in v0.7.87

### Proton and Wine compatibility

BBC Mods can now load on setups that lack the D3D11 function used for Strangers portraits. Bundled VISF v0.1.42 checks for that function when taking a photo. If it’s missing, the contact stays in your phone without a new portrait. Thanks to [nullexxx](https://github.com/fxceless/bbc-mods/pull/161) for the fix and for testing on GE-Proton 11-19 with LRP 1.4 RC4.

### Chinese translations

Chinese now covers more in-game menus, Siren messages, Body Studio options and launcher errors. The manager also clarifies which VDA keyboard preset works without a numpad. Thanks to [BulkCooper](https://github.com/fxceless/bbc-mods/pull/157) for the translations.

## What's new in v0.7.86

### VISF v0.1.41 — Lucia’s phone

Lucia can put her phone away and reopen it normally. Previously, closing the phone could leave her stuck holding an invisible phone, even if she hadn’t opened Siren. The reporter confirmed both cases in [issue #149](https://github.com/fxceless/bbc-mods/issues/149#issuecomment-8050289557).

Closing the phone cancels pending screen changes and keeps invitations you’ve already sent.

## What's new in v0.7.85

### VISF v0.1.40 — Siren for Lucia

In free roam as Lucia, open your phone with **Up** or **D-pad Up** and choose **Siren** (the pink bee). Only Lucia gets this app.

- **Dancers** lets you book one of 10 female dancers. Each profile shows the fee ($180–$350). Lucia pays when you choose **Send Home**.
- **Dates** lets you invite one of 50 women for free. Choose a profile directly, without swiping.

Confirm the invitation with **Send** in **WhatUp!**. Your guest can come to your safehouse, or you can follow the pickup marker. Once she’s nearby, use **Spend Time** or **Quick Start** (**F8** or **LB + D-pad Up**). With two compatible guests, choose **Pair** or **Trio**.

Siren works with the existing animation packs. Jason’s phone and Lucia’s Fappages and Pester contacts stay the same.

## What's new in v0.7.84

### VISF v0.1.39

The full collection now has **196 positions across 25 packs**. All 180 previous positions are included alongside **16 new positions** in three Foot Play packs.

- **Balance** adds 14 positions for Jason and one woman, from **Raised Leg** through **Shoulder Rest**. Use Quick Start on level ground or use a bed.
- **Table** adds **Table Edge** for the same pair. Use a supported table or kitchen counter.
- **Together** adds **Kneeling Kiss** for Lucia and one invited female guest.

During a compatible scene, use **Next Pack** (**LB + X**) to reach the pack. Hold **LB** and press **D-pad Right** or **D-pad Left** to move between positions. The new packs are included in the main download.

## What's new in v0.7.83

### VISF v0.1.38

- Jason has **18 new positions** with two female guests. Select **Trio** to cycle through all **23 positions** in one list, starting with **Reverse Seat**.
- Use **Next Stage** or **Previous Stage** to move through the list in either direction. On a controller, hold **LB** and press **D-pad Right** or **D-pad Left**. The list wraps at both ends.
- The full collection now includes **180 positions across 22 packs**.

## What's new in v0.7.82

### VISF v0.1.37

- **Lucia** can receive offers from men on foot in clubs or on the street. Negotiate a rate or wave them off. No car or dancing is required.
- **Jason** can be approached by women in clubs. Both opening lines get a 15 percentage point bonus when she starts the conversation. Follow-up replies use the usual interest system.
- **Ambient NPC Propositions** starts off. Enable it under **Pause → Mod Settings → Intimacy** in free roam. The feature skips mission and script-owned NPCs and stays inactive if the game layout or mission state cannot be verified.
- Pedestrians use short movement commands. Declining an offer, cancelling, or turning off the setting lets those commands expire without assigning the pedestrian a taxi role or changing their group.

Thanks to [mxft](https://github.com/mxft) for [#124](https://github.com/fxceless/bbc-mods/pull/124).

## What's new in v0.7.81

### VISF v0.1.36

- With two male guests, Lucia now adjusts her reach to each guest in **Kneeling Together**, **Kneeling Turn**, and **Low Squat**. The adjustment follows the guest when the two switch sides.
- With two female guests, **Entwined**, **Three Together**, and **Close Embrace** have revised hand placement, head spacing, and floor contact.

## What's new in v0.7.80

### VISF v0.1.35

- **Strangers** can now find the phone archive from the launch command, `LRP_GAME_DIR`, or the launcher's `game-dir.txt` and `launcher-config.json`. This fixes the case where the switch turned itself off because VISF couldn't find the game folder.
- **Physics strength** now has two sliders under **Pause → Mod Settings → Intimacy**. Adjust breast and butt movement independently from 0% to 200% in 5% steps. Your existing on and off settings carry over as 100% and 0%.
- **Wall positions** now use automatic alignment for Wall Seduction. Wall Pinned & Lifted and Wall Pressed From Behind limit added movement to 45% and respect lower settings.
- **Roadside clients** take a little longer to notice Lucia. You can keep her fully clothed. Changing outfits affects the wait and the odds without restarting the timer.

Thanks to [mxft](https://github.com/mxft) for [#120](https://github.com/fxceless/bbc-mods/pull/120), [#122](https://github.com/fxceless/bbc-mods/pull/122), [#123](https://github.com/fxceless/bbc-mods/pull/123), [#125](https://github.com/fxceless/bbc-mods/pull/125) and [#126](https://github.com/fxceless/bbc-mods/pull/126).

### Lucia Emotes v0.1.2 and Mod Manager

Custom solo `.panim` poses have a separate strength slider under **Pause → Mod Settings → Lucia Emotes**. Mod Manager displays nonzero strengths as **On**. Turning a setting off and back on in the manager resets it to 100%. Use the in-game sliders to set a custom level.

## What's new in v0.7.79

### VISF v0.1.34

- Call someone through Fappages, then invite another contact on Pester. Both guests can stay with you.
- With two compatible guests nearby, choose **Spend Time** or use **Quick Start** (**F8** or **LB + D-pad Up** by default). Choose **Pair**, **Trio**, or **Cancel** on clear, level ground indoors or outside. Beds also work.
- **Pair** uses two-person animations. **Trio** cycles only through three-person animations that match the group.
- Seven packs add 20 positions, bringing the total to 162 across 22 packs. The new packs cover foot play, two-woman scenes, and three trio combinations.

## What's new in v0.7.78

**Salon Plus v0.1.5 and Body Studio v1.5.5** keep hair color and makeup together when you switch salon tabs. Purchased changes stay in place when you return to the chair or cancel another preview. [Confirmed in #114](https://github.com/fxceless/bbc-mods/issues/114#issuecomment-7969791612) with both Salon Plus options on and off.

## What's new in v0.7.77

- **BBC Mod Manager v0.3.77** shows [where to put BBCVIHook mods](#where-to-put-bbcvihook-mods) under **Mods → BBCVIHook**. Select **Open launcher folder** to start in the right place for VDA or LRP.
- **Body Studio v1.5.4** keeps Lucia’s earrings off after you remove them through **Accessories** in the safehouse or car wardrobe. Browsing other pairs leaves your selection alone. [#109](https://github.com/fxceless/bbc-mods/issues/109)

## What's new in v0.7.76

**[BBCVIHook 0.5.9.4](https://github.com/Bd105/BBCVIHook/releases/tag/v0.5.9.4)** fixes a VI Emotes 1.0.23 timeout after selecting Office Chariot. You can switch dances, walk to cancel, and start another dance. The original mod files work as installed.

BBC Mod Manager 0.3.76 keeps your existing BBCVIHook setting under **Mods → BBCVIHook**.

## What's new in v0.7.75

**[BBCVIHook 0.5.9.3](https://github.com/Bd105/BBCVIHook)** is included in BBC Mod Manager 0.3.75. Script-based mods work. Animation-based mods can fail because of conflicts.

Open **Mods → BBCVIHook** to control script loading on the next launch. The switch defaults to on. Install trusted scripts separately. For hook issues, use the [BBCVIHook issue tracker](https://github.com/Bd105/BBCVIHook/issues).

## What's new in v0.7.74

- Lucia can flirt with men on the street and in clubs. Starting a new conversation round no longer makes someone turn back after they walk out of range.
- Jason’s timed VIP offers recognize English prompts at Delights Cabaret and NINE1NINE. An unfinished hold expires with the offer.
- Hold **F9** or **LB + Y** for 0.4 seconds to adjust either actor’s outfit. Close the menu and tap the same control to restore both original outfits. See [Individual outfit controls](#individual-outfit-controls).

## Also included from v0.7.73

- Body Studio v1.5.3 fixes [OBody outfit restoration](https://github.com/fxceless/VICBBE/issues/8#issuecomment-7931464778). Mandy keeps her face and regains her original outfit, and ambient NPCs redress after repeated toggles.
- Jason's Flirt prompt checks the focused NPC again before starting an interaction ([#96](https://github.com/fxceless/bbc-mods/pull/96)).

## In-scene controls

- Press **C** or hold **LB** and click the **right stick** during a scene. Both characters play a short reaction and return to the current stage. Pressing again during playback won’t restart the clip.
- Added matching animations for 126 stages, including the seven POV positions. Vehicle scenes keep the effect only.
- The effect follows the body mesh as the character moves. When a surface is unavailable, the mark is skipped to avoid floating in midair.
- Adjust effects, intensity and automatic timing in the in-game VISF settings.

The update includes the animations, textures and both DLLs. Animation sources include Billyy’s OStim clips. Effect resources are adapted from OCum Ascended.

### Individual outfit controls

Tap **Cycle Outfit** to cycle presets. Hold it for **0.4 seconds** to change one actor’s clothes during a scene. The defaults are **LB + Y** on Xbox and **F9** on keyboard. With the default controller binding, **LT + Y** also works if no other action uses it.

| Action | Xbox | Keyboard |
| --- | --- | --- |
| Switch between player and partner | D-pad left/right | Left/right arrows |
| Select a clothing group | D-pad up/down or right stick | Up/down arrows |
| Toggle the selected group | A | Enter |
| Close the menu | B | Backspace |

You can toggle tops, bras or pasties, bottoms, underwear, shoes, and accessories separately. Groups the actor doesn’t have show **Unavailable**. Your choices carry over when you switch positions. After editing, close the menu and tap **Cycle Outfit** to restore both original outfits.

## Body Studio

**Body Studio v1.5.5** respects earring changes made in **Accessories** and keeps the original OBody outfit saved until restoration is confirmed. Keep your existing presets and grooming files.

## Vocal intensity

**Vocal Intensity** is available under **Pause → Mod Settings → Intimacy**. Choose **Soft** to keep the original voices, **Normal** for occasional extra reactions, or **Wild** to hear them earlier and more often. Normal is the default.

## Camera and movement controls

**Movable cameras** — During a scene, tap **LB + RB** or **F6** to cycle to either POV or Cinematic Close-Up. Release the bumpers, then look around with the **right stick** and zoom with **LT / RT**. On PC, use the mouse and scroll wheel.

**Free Scene Movement** is off by default. Enable it under **Pause → Mod Settings → Intimacy** to move the whole scene through walls, furniture and floors. With **Whole Scene** selected, press **RB + left stick click** or **Numpad 5** to reset.

[See the patch notes](PATCH-NOTES.md)

## Interface language

In **Mod Settings → Language**, choose **简体中文** for Simplified Chinese or **English** to use English throughout. **Default** keeps the interface in English and lets Custom Radio follow the game language. The choice is stored in `bbc-language.txt` beside `mods.ini`. In BBC Mod Manager, use **简体中文 / English** in the title bar to set the manager language separately. Text with no translation stays in English.

## VISF club shifts

Lucia can clock in at Delights Cabaret and NINE1NINE as well as Jack of Hearts. At Delights, approach the cage to start a show or switch moves. At NINE1NINE, choose **Dance on Stage** and then **Return to Floor** to continue the same shift. Use **Clock Out** to finish work. VIP placement at NINE1NINE is experimental.

When a VIP offer appears, hold **X** on Xbox or **B** on keyboard to accept. **G** also works on keyboard. The mod reads the game’s controls to recognize the timed Continue/Exit choice. It checks small areas of the foreground HUD locally for the cash stack at Jack of Hearts or as a fallback for English and Russian prompts. It does not save or send those images. At Delights and NINE1NINE, a successful booking costs $150 and $500 respectively, or is free after four tips. Disable **Strip Club VIP Happy Ending (Jason)** to turn off the offers and HUD sampling.

## Partner prompts

Turn off **Jason & Lucia Prompts** in **Pause → Mod Settings → Intimacy** to hide **Spend Time** and partner prompts at furniture, by walls, and inside or near parked cars. The switch defaults to on. You can still send an invited partner home, use manual shortcuts and interact with other contacts.

## Included Mods

| Module | What it does |
| --- | --- |
| **Mod Settings** (`src/pause_entries.rs`, `src/native_screen.rs`, `src/switches.rs`) | Adds a native **Mod Settings** entry to the pause menu (ESC), directly below **Settings**. Every installed mod gets its own tab with toggles and choices, controller and keyboard support, instant live changes (no restart), and persistence in `mods.ini`. |
| **Custom Radio & Free Spotify** (`mods/custom-radio`) | Adds native **Spotify**, **YouTube**, and **Local Music / Web Stream** stations straight into the game's Radio Wheel, a **native Radio app on Jason's smartphone** (full-screen player with album art, progress bar & native `A` / `D-Pad` / `R3` / `B` prompts, chaining cleanly with VISF's Pester & Fappages), **and physical world radio sets** (house/gym radios within 25 m with squared distance fade & native `Y` volume). Features dedicated custom icon tiles (no vanishing stock icons, safe with *The Vault*), native station names, headphones mode on foot (`RB + D-Pad Down` or phone Play/Pause), native help text notifications (track & volume, configurable for on foot and in vehicles), 12 in-game languages matching the game's language setting, live framed Spotify album art, car radio on/off switch detection, controller `RB` chords (`RB + D-Pad Right/Left/Down/R3`), car-radio loudness calibration, and dynamic ducking during phone calls, dialogue, and cutscenes. Works with **Free Spotify** (`open.spotify.com` or Desktop app), YouTube playlists/videos, and local MP3/WAV/FLAC/M4A/OGG folders. Includes the noob-friendly **`Edit-Radio-Stations.cmd`** GUI Station Editor (also launchable with 1 click inside BBC Mod Manager). |
| **Undress, Character Swap & Wardrobe** (`mods/undress-wardrobe`) | Adds a dedicated **CLOTHES** tab to the loadout wheel (`WEAPONS \| ITEMS \| CLOTHES`, cycled with `RB` / `Q`, toggle live with `A`/`Cross`/`Enter` or `D-pad Down`; works in both Hold and Hold & Release loadout modes); lets Lucia play as **Lucia**, **Mandy**, or **Vicki** via **Mod Settings → Undress** while keeping each character's own body shape, skin, nipples/areolas, and exact skin-tone-matched genitals intact; and adds a **Mandy and Vicki** mix-and-match tab (33 outfits & individual pieces) to Lucia/Mandy/Vicki's safehouse wardrobe. |
| **Car Trunk Wardrobe** (`mods/car-wardrobe`) | Stand behind your **Personal Vehicle** or **last-driven vehicle** for a native 3D floating **`Wardrobe`** button prompt (`INPUT_CONTEXT_X` — Keyboard/Mouse, Xbox & DualSense) that **instantly** opens the game's real **Safehouse Wardrobe** right at the back of your car (using background native asset & catalog pre-warming). Works for **Jason**, **Lucia**, **Mandy**, and **Vicki** with full savegame persistence, **VI CBBE Body Studio & Naked Wardrobe**, and the **Mandy and Vicki** tab. Toggleable anytime under **Pause Menu → Mod Settings → Car Trunk Wardrobe**. |
| **Lucia Emotes** (`mods/lucia-emotes`) | Adds a **100% native 4th `EMOTES` tab** directly inside the loadout radial wheel (**`WEAPONS \| ITEMS \| EMOTES \| CLOTHES`**, cycled with `RB` / `Q`) for **Lucia** and female character swaps (**Mandy**, **Vicki**, etc. — automatically hides on **Jason**). Features **8 custom 128×128 MSAA radial icons**, **71 native `anim.rpf` clips** (**Twerk**, **Seductive Dance**, **Strip & Tease**, **Floor & Lounge**, **Flirt & Model**), **12 included solo `.panim` poses** (plus drop-in `mods\lucia_emotes\poses\` support with optional breast/butt spring physics), **5 native `FaceEngine` moods**, native bottom-right **`CUiPrompt`** controls (`Y`/`E` Next Variant, `X`/`R` Facial Mood, `B`/`V` Stop), and live toggles under **Pause Menu → Mod Settings → Lucia Emotes**. |
| **Classic Mode** (`mods/classic-mode`) | Play it the old-school way. Independent switches in **Mod Settings** & **BBC Mod Manager**: **Free combat** (guns work everywhere — no-weapon areas, calm zones, and protected targets no longer stop you), **Steal any car** (steal any vehicle including neighborhood and locked cars using vanilla the Xbox title break-in/minigame mechanics with full police alerts), **Kill essential characters**, **Kill mission allies**, **Free karma** (no negative reputation or relationship changes), and **Reset karma & relationship to positive max** (maxes Jason & Lucia's relationship to 100/100 and resets reputation/temperament stats to positive max immediately and on save load). |
| **First Person** (`mods/first-person`) | First-person camera on foot and in vehicles as camera view 4 of the game's own camera selector (hold D-pad down + X, or keyboard Z / Down arrow + Space), or press **F4** directly. Stays on while aiming, shooting, and entering/exiting vehicles. |
| **Chainsaw Weapon (WIP)** (`mods/chainsaw`) | **Work In Progress (WIP)** native playable gas Chainsaw (`prop_am_chainsaw_01a`) added directly to the game's Weapon Wheel (**Melee wedge**, coexisting alongside your Hunting Knife with a custom 256×256 icon and `"Chainsaw"` label). Includes embedded Vice City 2-stroke pull-start, idle, and rev audio, two-handed procedural arm IK, pull-start crank, stationary combo swing, forward thrust (**Hold `R2` / `RT` / `LMB`**), wide horizontal crowd sweep (**Hold `L2 + R2` / `LT + RT` / `RMB + LMB`**), crouch support, full **PlayStation DualSense** support (analog `R2`/`L2`, adaptive triggers, and 48 kHz USB HD haptic feedback), and native in-game gore/dismemberment, blood spray, vehicle sparks, and controller rumble. *(WIP note: minor pinching on one arm is still being refined for a future update.)* |
| **VI CBBE — Body Studio v1.5.5** (`mods/vi-body`, [standalone project](https://github.com/fxceless/VICBBE)) | Customize Lucia, Mandy, Vicki and Jason in nine categories. Character Swap mixes compatible faces, hair and bodies. Includes face and body presets, OBody, live previews, starter presets and the preset installer. |
| **VISF — VI Sex Framework (WIP)** (`mods/intimacy`, standalone repo: **[fxceless/VISF](https://github.com/fxceless/VISF)**) | **Work In Progress (WIP)** native pair and trio animation framework supporting **BOTH playable protagonists (Jason & Lucia — including Jason ↔ Lucia mutual intimacy & Character-Swapped Mandy & Vicki)**. **NEW in v0.1.23:** **Dedicated SFM First-Person POV Pack (`sfm_pov_pack`, 7 First-Person Positions)** with scoped auto-POV camera & automatic upper-body/chest-hair hiding (activates ONLY inside first-person packs and immediately restores 3rd-person `Orbit` + upper body on exit) + **Whole-Pack Skipping Hotkeys** (`\` / `Insert` & `Delete` on KB, `LB + X` / `L1 + Square` & `LB + A` / `L1 + Cross` on controller) on top of 24 third-person packs (**196 positions across 25 bundled `.panim` packs**). Also includes **Lucia Reversed Escort / Stripper Incall App (Fappages)** (manage Lucia's own live incall listing at Standard `$250–$450` or VIP `$400–$750`, accept 9 paying male clients via reversed WhatUp! chat, perform **Private Apartment Pole Shows** OR **Private Floor/Twerk & Strip Shows** in any safehouse without a pole for live **3D `anm_paper` flying cash tips** + full payout, give **Private Apartment Couch/Chair Lap Dances** with `+$250` VIP Happy Ending upsells, and earn real Wallet cash on Full VIP VISF sessions; legacy *Hire Male Escorts* mode stays toggleable in Mod Settings) + **PlayStation DualSense Support, Thrust-Impact Haptics & 4-Level Controller Rumble**. Also includes **Native Jack of Hearts Strip Club Job** (clock-in, solid stage unlock, real brass pole snapping, off-stage tipping patrons, and 2F VIP booth private dances + VISF happy endings), **Jason ↔ Lucia Mutual Intimacy**, **Club & Street Flirting ("Rizz") for Jason (women) & Lucia (men)**, **Pester v2 (50 Unique Women, 0% Rejections + 50 AI Portraits)**, **Lucia Street Escort & Street Twerk** (works on **any outdoor street** — press **`T`** on KB or **`LB + D-Pad Down`** on controller on foot as Lucia/Mandy/Vicki), **Playable Lucia Support** (6 story male contacts, **Siren** for booking female dancers and inviting women on dates, **Fappages & Pester Men's Editions**, skin-tone-matched male NPC genitals with 6-bone erection posing, male-to-female cunnilingus/facesitting/69 tracking, 42-slot full strip, and automatic Character-Swapped Mandy/Vicki anatomy), **Customizable KB+M & Controller Keybinds**, **Real Crib Furniture** across **15 safehouses**, **Public & Alley Walls**, **Parked Car Sex & Open Pickup Truck Beds**, **Jason's Fappages** (10 female escorts), **Mandy** (*Pipework* sink branch + Contacts & WhatUp! Bootycall), and **196 positions across 25 bundled `.panim` packs**. **⚠️ Compatibility Warning:** Having other mods enabled alongside VISF may potentially cause bugs or conflicts — disable other mods while using VISF if you hit any issues. **1-Click Texture Patchers:** Click **Apply Pester & Fappages UI Patch** inside BBC Mod Manager (or run `Pester-UI-Patcher.exe`) for Pester's 50 AI portraits + custom phone icons, and **Apply Mandy Areola Patch** (or `Mandy-Areola-Patcher.exe`) for Mandy's matching chest areolas. |

This repository contains no game files, assets, or executable code from the game. Every module verifies the target function bytes before patching anything and cleanly skips if bytes do not match.

---

## Ambient NPC Propositions

Men can approach Lucia on foot in clubs or on the street. Choose **Negotiate with Client** to set a rate and lead him to a nearby spot, or **Wave Client Off** to decline. No car or twerking is required.

In clubs, a woman can approach Jason first. **Play It Smooth** and **Be Bold** each get a 15 percentage point boost on the opening line. Follow-up replies use the usual interest system. You can also walk away.

Automatic offers are off by default. Enable **Pause Menu → Mod Settings → Intimacy → Ambient NPC Propositions** to try them in free roam. The mod skips mission entities and script-owned pedestrians. If it cannot verify the game layout or mission state, automatic offers stay inactive. Manual flirting and roadside drivers still work with the setting off.

## Strangers on Jason’s phone

Strangers is included in the normal mod DLL for stock VDA and LRP. It needs no separate setup or texture patch. In **Mod Settings → Intimacy**, turn on **Intimacy Framework** and **Strangers (Jason's Phone)**. Strangers is off by default. Leave **Club & Street Flirting (Jason & Lucia)** on to meet new contacts (Strangers only saves Jason's flirts for now).

After a successful flirt, open Strangers on Jason's phone. Like a card to message the contact through WhatUp! and invite her back in her saved outfit. Press **Y** or **Delete** twice on a card to remove it. Restart to reuse a deleted slot.

Up to 31 contacts and their portraits stay in the local `strangers` folder beside the runner. A portrait uses one frame from the focused game window only. If Windows blocks capture or the game loses focus, the contact stays saved without a new photo.

## Launcher Support: LRP & VDA

All BBC Mods and VISF are loaded via a **universal, version-independent DLL loader** (`xinput1_4.dll` + `bbc_mods.dll`):

- **LRP** (`v1.2.2+` through `v1.4+`, both **NVIDIA** and **AMD** builds): Installs into `bin\xinput1_4.dll`, `bin\bbc_mods.dll`, `bin\mods\custom_radio.dll`, `bin\mods\chainsaw.dll`, `bin\mods\vi_body.dll`, `bin\mods\car_wardrobe.dll`, `bin\mods\lucia_emotes.dll`, `mods\lucia_emotes\poses\*`, and `mods\intimacy\packs\*` without ever replacing `bin\lrp.exe` — stays intact across upstream **LRP** updates.
- **VDA** (`v0.6.3–v0.7.0+` flat layout): Installs `xinput1_4.dll` and `bbc_mods.dll` beside `vda.exe` (with `mods\custom_radio.dll`, `mods\chainsaw.dll`, `mods\vi_body.dll`, `mods\car_wardrobe.dll`, `mods\lucia_emotes.dll`, `mods\lucia_emotes\poses\*`, and `mods\intimacy\packs\*` in the VDA root) without touching `vda.exe` or `vda-launcher.exe`. Works seamlessly with **VDA Launcher**, preserves all mods across VDA's built-in updater, and shares raw mouse input non-invasively with VDA's aiming thread.
- **Supports extra drop-in DLL plugins** in `mods\*.dll` exporting `extern "C" fn bbc_mod_init(base: usize, tls_index: u32)`.

---

## The Easy Way: BBC Mod Manager (No Building Needed)

1. Open **[Releases](../../releases)** and download **`BBC-Mod-Manager.exe`** from the latest release.
2. Run it. *(If Windows SmartScreen warns because the exe is unsigned, click **More info → Run anyway**.)*
3. **Install** tab, Step 1: Choose **LRP** or **VDA** — BBC Mod Manager auto-detects nearby **LRP** (`bin\lrp.exe`) and **VDA** (`vda.exe`) folders, remembers both separately, and lets you switch between them in 1 click (or click **Browse** to pick any folder). No launcher yet? Click **Get LRP** or **Get VDA**.
   - On **LRP**, when a newer upstream release is out on **LRP**, Step 1 shows an **Update to vX.Y.Z** button that updates LRP in place while keeping your mods, `mods.ini`, `options.ini`, `launch.ps1`, saves (`data\`), and shader cache (`cache\`) intact.
   - On **VDA**, BBC Mod Manager auto-selects `vda-launcher.exe` (changing the Play button to **Open VDA**), auto-detects your the Xbox title `gameDir` from `launcher-config.json` for both the 1-click **Pester & Fappages UI Art Patcher** and **Mandy Areola Patcher**, and lets VDA Launcher's own updater handle VDA updates while keeping all BBC mods intact.
4. Step 2: Click **Install**. The manager downloads the universal mod package (`bbc-mods-universal-*.zip`), verifies its SHA-256 checksum, and installs `xinput1_4.dll`, `bbc_mods.dll`, `custom_radio.dll`, `chainsaw.dll`, `vi_body.dll`, `car_wardrobe.dll`, `lucia_emotes.dll` (+ starter solo `.panim` poses), and VISF `.panim` animation packs into the right layout for LRP or VDA automatically.
5. **Mods** tab: Toggle the mods you want and click **Play** (or **Open VDA**). You can also toggle them live in-game under **Pause Menu → Mod Settings**.

- **Automatic updates**: On launch, BBC Mod Manager checks `Bd105/bbc-mods` for newer mod packs (toggleable under **Settings → Updates → Auto-update mods**) and notifies you if a newer `BBC-Mod-Manager.exe` is out (1-click self-update).
- **Undo anytime**: Click **Restore** on Step 4 to cleanly remove installed mod DLLs (`xinput1_4.dll`, `bbc_mods.dll`, `mods\custom_radio.dll`, `mods\chainsaw.dll`, `mods\vi_body.dll`, `mods\car_wardrobe.dll`, `mods\lucia_emotes.dll`). Your `mods.ini`, `custom-radios\`, `mods\lucia_emotes\poses\`, and launcher exe stay untouched.
- **Controls**: Mouse, keyboard (`↑`/`↓`/`←`/`→`, `Enter`, `Esc`, `Q`/`E` for tabs, `P` to play), or controller (D-pad / stick, `A`/`B`, `LB`/`RB`, `Start`).
- **Requirements**: Windows 10 or 11 (WebView2 runtime, pre-installed on Windows 11). Needs no administrator rights and modifies nothing outside your launcher folder.

---

## Where to put BBCVIHook mods

Close the game. In **BBC Mod Manager → Mods → BBCVIHook**, check **Enable BBCVIHook on launch**. Only install mods you trust.

Start in the launcher folder that contains `mods.ini`. On **VDA**, this is the folder with `vda.exe`. On **LRP**, it’s the folder containing `bin`. Keep BBCVIHook mods outside `bin`.

Extract the mod and copy its files to the matching folder. Create any missing folders.

| Mod type | Folder |
| --- | --- |
| Luau scripts (`.luau`) | `mods\BBCVIHook\scripts\` |
| ViceHook scripts (`.asi`) | `mods\BBCVIHook\vice\` |
| VISE-style native plugins | `mods\BBCVIHook\plugins\` |
| BBCVIHook SDK plugins | `mods\BBCVIHook\` |

For example, place `MyMod.luau` directly at `mods\BBCVIHook\scripts\MyMod.luau`. Keep the mod’s libraries and media in their original subfolders. Leave the bundled `compat` and `lib` folders intact.

Launch the game after copying the files. For ZIP inspection and troubleshooting, see the [BBCVIHook setup guide](https://github.com/Bd105/BBCVIHook/blob/main/COMPATIBILITY.md).

### Install Kerosene with BBCVIHook

1. Close the game. In **BBC Mod Manager → Mods → BBCVIHook**, check **Enable BBCVIHook on launch**.
2. Extract the Kerosene ZIP to a temporary folder. Skip its installer. Leave the ZIP’s `xinput1_4.dll` and `ViceHook.dll` in the temporary folder so you keep the BBC Mods loader and BBCVIHook’s compatibility files.
3. From the ZIP’s `mods` folder, copy **only `Kerosene.asi` and the entire `Kerosene` folder** into `mods\BBCVIHook\vice\`. Keep them side by side and preserve all subfolders.

Your launcher folder should look like this on both VDA and LRP. On LRP, `mods` goes beside `bin`.

```text
Launcher folder/
├── mods.ini
└── mods/
    └── BBCVIHook/
        └── vice/
            ├── Kerosene.asi
            └── Kerosene/
                ├── locales/
                ├── pricedown/
                ├── themes/
                └── …
```

Launch the game and enter free roam. Press **F4** (the default key) to open Kerosene. If the menu stays closed, check `logs\bbc-mods.log` for `[BBCVIHook] Loaded Vice plugin Kerosene.asi`.

## Custom Radio & Free Spotify Setup

The radio wheel expands when you have more than 30 stations in total. Use **LT / RT** to skip tracks on the active custom station. Custom Radio remembers your last station in `custom-radios\cache\last_station.txt`. To reset it, close the game and delete that file.

### New Game crash with the original radio wheel patch

If you installed the [original wheel patch](https://github.com/fxceless/bbc-mods/issues/55) and New Game stops at `0x03BDDB83`, check `logs\custom-radio.log` for `custom icons via RequestTiledTex`. That patch can keep icon requests alive when the game unloads the store ([#85](https://github.com/fxceless/bbc-mods/issues/85)). The corrected build logs `streaming=on-demand` when it registers the icon store.

Close the game and restore the bundled `custom_radio.dll` from your BBC Mods release to `mods\` on VDA or `bin\mods\` on LRP. On LRP, move any override at `mods\custom_radio.dll` outside the plugin folders first. Keep your `custom-radios\` folder and `mods.ini`.

### Easiest Way: Use the GUI Station Editor (`Edit-Radio-Stations.cmd`)

You do **not** need to edit any text files to create stations or change radio options:

1. In **BBC Mod Manager → Mods → Custom Radio & Free Spotify**, click **Edit Radio Stations** — **or** open your LRP / VDA folder and double-click **`custom-radios\Edit-Radio-Stations.cmd`**.
2. Use the buttons in the window to manage your stations:
   - **+ Add YouTube Playlist**: Paste any YouTube playlist or video link (the station name auto-fills from YouTube). If `yt-dlp` / `ffmpeg` aren't installed yet, click **Install YouTube Tools** at the bottom once.
   - **+ Add Local Music Folder**: Pick any existing folder of `MP3 / WAV / FLAC / M4A / AAC / OGG / WMA` songs on your PC, or create a new folder inside `custom-radios\`.
   - **+ Add Internet Radio**: Paste any direct Icecast / Shoutcast `.mp3` or `.aac` stream URL.
   - **Free Spotify (Web Player or Desktop)**: Included out of the box — open [open.spotify.com](https://open.spotify.com) in Chrome/Edge/Brave/Firefox (or the free Spotify Desktop app), press Play on a song once so Windows sees Spotify, and select the green **Spotify** icon on the in-game Radio Wheel.
   - **Settings tab**: Adjust default volume, Shuffle, Radio Clock, Pause in Menu, Cutscene/Phone Ducking, Headphones (Play on Foot), and the track / volume notifications on foot and in vehicles.
3. Click **Save All Changes**. If the game is already running, apply changes live via **Pause Menu → Mod Settings → Custom Radio → Reload Stations**.

Custom Radio remembers the last volume you chose in game across restarts. Changing the default volume in the editor or `stations.ini` overrides that choice on the next reload or launch. To reset the saved volume, close the game and delete `custom-radios\radio-volume.txt`.

### Manual Way (Without Using the `.CMD`)

Everything the `.CMD` editor does is stored in plain text in **`<launcher folder>\custom-radios\stations.ini`**, which you can open and edit in Notepad at any time:

```ini
[settings]
volume = 70
play_on_foot = 0
duck_in_cutscenes = 1
pause_in_menu = 1
notify_track_foot = 1
notify_track_vehicle = 1
notify_volume_foot = 1
notify_volume_vehicle = 1
shuffle = 1
radio_clock = 1
ytdlp_path =
ffmpeg_path =

[station.spotify]
name = Spotify
type = spotify

[station.my_youtube]
name = Late Night Drive
type = youtube
url = https://www.youtube.com/playlist?list=YOUR_PLAYLIST_ID
shuffle = 1

[station.my_folder]
name = My MP3s
type = folder
path = C:\Users\YourName\Music\ViceCity
shuffle = 1

[station.lofi]
name = Vice Lo-Fi FM
type = stream
url = https://streams.ilovemusic.de/iloveradio17.mp3
icon = https://example.com/lofi-logo.png
```

- **Custom station icons**: Add `icon = <image URL or file path>` to any station to replace its Radio Wheel and phone icon. Supported formats are PNG, JPG, WEBP, GIF, BMP and ICO. Images are decoded by the mod itself, so this works on Windows and under Proton/Wine.
  - **URL**: e.g. `https://example.com/logo.png`. Downloaded icons are cached in `custom-radios\cache\icons\` and still show when you're offline.
  - **Relative path**: resolved inside `custom-radios\`, e.g. `icons\my-station.png`.
  - **Absolute path**: either a Windows path such as `C:\Pictures\logo.png` or, under Proton, a Linux path such as `/home/me/Pictures/logo.png` or `~/Pictures/logo.png`.
  - **Music folders**: an `icon.png` / `icon.jpg` placed inside the folder is picked up automatically.
  - Non-square images are fitted without cropping. Changes apply with **Reload Stations**.

- **Auto-detected local folders**: You can also simply create any subfolder inside `<launcher folder>\custom-radios\` (for example `custom-radios\My Custom Station\`) and drop `.mp3`, `.wav`, `.flac`, `.m4a`, `.aac`, or `.ogg` files into it — every folder with audio files automatically becomes its own Radio Station even without adding it to `stations.ini`.
- **Audio decoding (Windows & Proton/Wine)**: Local MP3 / FLAC / WAV / M4A / AAC / ALAC / OGG Vorbis files and MP3 / AAC / OGG web streams are decoded by a built-in decoder, with no Windows codecs or `ffmpeg` needed. This works the same under Proton/Wine, where Windows Media Foundation decoding usually fails. Opus and WMA files, plus YouTube stations, still need `ffmpeg.exe` (put it in `custom-radios\tools\` or set `ffmpeg_path`).
- **Resume Local Stations** in Mod Settings → Custom Radio is off by default. Enable it to resume each folder on the next tune, even after restarting. It takes precedence over Radio Clock for folders. A background writer saves on track start, playback pause, menu entry and station changes, with a backup every 30 seconds of playback. An abrupt exit can lose progress since the last completed write. Delete `custom-radios/radio-resume-*.txt` with the game closed to reset bookmarks.

### In-Game Radio Controls

**Audio Output** in Mod Settings → Custom Radio routes local tracks and streams to the system default or a specific Windows playback device. The choice is saved in `custom-radios/radio-output.txt`. If a selected device disconnects, reconnect it or choose another output. Spotify and game audio keep their own routing.

- **Smartphone Radio App** (open **Radio** on Jason's phone):
  - **A** — Play / Pause (on foot: puts Headphones on / off)
  - **D-Pad Left / Right** — Previous / Next Track
  - **D-Pad Up / Down** — Previous / Next Custom Station
  - **R3** (Click Right Stick) — Cycle Volume (`20% / 40% / 70% / 100%`)
  - **B** — Back to Phone Home Screen
- **Controller** (while holding **D-Pad Left** with the Radio Wheel open):
  - **LT / RT** — Previous / Next Track
  - **R3** (Click Right Stick) — Cycle Volume (`20% / 40% / 70% / 100%`)
  - **X** — Play / Pause
- **Controller chords** (work anytime a custom station is tuned, no need to open the Radio Wheel — hold **RB**):
  - **RB + D-Pad Right** — Next Track
  - **RB + D-Pad Left** — Previous Track
  - **RB + D-Pad Down** — Play / Pause
  - **RB + R3** (Click Right Stick) — Cycle Volume (`20% / 40% / 70% / 100%`)
  - **RB** on its own still cycles stations normally.
- **Keyboard** (works anytime):
  - **PgUp / PgDn** (or Media Next / Prev) — Next / Previous Track
  - **Home / End** — Volume Up / Down
  - **F6** (or Media Play/Pause) — Play / Pause
  - **[ / ]** — Cycle Custom Stations
- **Pause Menu → Mod Settings → Custom Radio**: Switch stations, adjust volume, toggle Headphones (Play on Foot), or click **Reload Stations** without restarting the game.
- **Local Playback Mode** lets you choose Sequential, Shuffle or Repeat one for folder stations. The current song keeps playing when you switch modes. Use existing settings follows the original shuffle options. The override is saved in `custom-radios/radio-playback.txt`.
- **Spotify Album Art**: while the **Spotify** station is tuned, its Radio Wheel slot displays the playing track's album cover in a rounded frame with a miniature green Spotify badge in the corner; when any other station is tuned (or no cover is available), it shows the full green Spotify logo.

---

## Undress, Character Swap & Mandy/Vicki Wardrobe

### Loadout Wheel — `CLOTHES` Tab
1. Open the loadout wheel with **LB** (keyboard: **Tab**) — works in both **Hold** and **Hold & Release** (`Settings → Gameplay → Accessibility → Loadout`) modes.
2. Press **RB** (keyboard: **Q**) to cycle **WEAPONS → ITEMS → CLOTHES → WEAPONS**.
3. Highlight **Top**, **Bra / Pasties**, **Bottoms**, **Underwear**, **Shoes**, or **Accessories** and press **A / Cross / Enter** (or **D-pad Down / Down Arrow**) to take that piece off or put it back on live while the wheel stays open — or hover a slot and close the wheel directly.
4. Works on **Lucia**, **Jason**, **Mandy**, and **Vicki**, keeping each character's own body shape, skin tone, and nipples/areolas intact.

### Character Swap (`Lucia plays as`)
- Open **Pause Menu (ESC) → Mod Settings → Undress → Lucia plays as** and select **Lucia (herself)**, **Mandy**, or **Vicki**.
- Your choice is saved to `<launcher folder>\character-swap.ini` beside `mods.ini`.

### Safehouse Wardrobe — `Mandy and Vicki` Tab
- Open the safehouse wardrobe as **Lucia**, **Mandy**, or **Vicki** and tab to **Mandy and Vicki** (`RB` / `LB`).
- Browse **33 curated outfits & individual mix-and-match pieces** (Mandy's bikinis, Vicki's bikinis, fishnets, stockings, corset, X-pasties, and full outfits) with live 3D preview on hover and **Select (`A`)** to equip.
- **Mandy and Vicki Outfit Unequip Options** work across the 33 outfit and piece entries. Select a fully worn outfit again to take it off. In a mixed outfit, select a worn piece again to take off just that piece. Hovering previews the item. Other clothing and saved combinations stay in place.
- Mix and match freely with every native wardrobe tab (**Tops**, **Bottoms**, **Footwear**, **Accessories**) — your equipped pieces persist when switching tabs and exiting/re-opening the wardrobe.
- Can be toggled on or off anytime via **BBC Mod Manager** or **Pause Menu → Mod Settings → Undress → Mandy & Vicki Wardrobe Tab**.

### Mandy Skin & Areola Texture Patch (Required for BOTH VI CBBE & VISF)
- stock game ships Mandy's chest diffuse texture (`#988` in `data\ttdb\peds\ttdb_peds_1_3.ttpf`) without painted areolas. (Lucia and Vicki's nipples, areolas, and skin-tone-matched vaginas work automatically with zero texture patches.)
- **Required once for BOTH VI CBBE (standalone or via BBC Mod Manager) and VISF:** Open **BBC Mod Manager → Mods → VI CBBE**, **VISF**, or **Undress, Character Swap & Wardrobe** → **Mandy Skin & Areola Texture Patch** and click **Apply Mandy Areola Patch** (automatically backs up `ttdb_peds_1_3.ttpf.bbc-orig`, patches only Mandy's chest diffuse procedurally in ~1s with zero game assets redistributed, and offers 1-click **Restore Original Texture**). Apply it once and all mods share it automatically.
- **Standalone**: Download **`Mandy-Areola-Patcher.exe`** from **[Releases](../../releases)** and double-click it (or run `--status` / `--patch` / `--restore <the Xbox title folder>`).

### VISF — Lucia Street Twerk & Street Escort Controls (Any Outdoor Street)
- **Start Twerking / Attracting Clients:** Works on **any outdoor street across Leonida** (not restricted to one street). Stand **on foot outdoors** as **Lucia** (or Character-Swapped **Mandy** / **Vicki**) with **no active companion** and nearby traffic or a parked car (`~10–48 m`), then press:
  - **Keyboard:** **`T`** *(release `Shift` / `Ctrl` / `Alt` first)*
  - **Controller:** **`LB + D-Pad Down`** *(note: **VI OBody** also defaults to `LB + D-Pad Down` — rebind OBody under **Mod Settings → OBody** if running both)*
- **Not the Emotes Wheel:** The **Lucia Emotes** radial tab (`WEAPONS | ITEMS | EMOTES | CLOTHES`) plays solo animations only — always press **`T`** / **`LB + D-Pad Down`** to start street solicitation.
- **Attracting clients** — You can stay fully clothed. Taking off your top or stripping fully makes passing drivers more likely to notice you sooner. Changing outfits keeps the time you’ve already spent dancing. If no driver qualifies, a client can appear in a nearby parked car after a longer wait.
- **In-Encounter Prompts:** **`[Y / E]`** Next Twerk Style / Negotiate (`$200` Keep Outfit or `$350` Nude) / Get In Passenger Seat / Start Outdoor Spot (Car Hood, Trunk, Wall, Street); **`[X / G]`** Strip Top → Naked → Restore / Wave Client Off / Tell Client to Park Here / Front Seat; **`[B]`** Stop Twerking / Backseat or Truck Bed. Make sure **Pole Dance & Street Twerk (Lucia)** and **Street Escort Solicitation** are enabled in **Pause Menu → Mod Settings → Intimacy**.

### VISF — Pester & Fappages UI Art Patch & Honest Limitations
- **Pester & Fappages UI Art Patch (1-click, required once for custom photos/icons):** stock game `data\ttdb\ui\ttdb_ui.ttpf` does not ship Pester's 50 custom AI profile portraits or the custom circular Pester (flame) and Fappages (`"FP"`) phone icons. Open **BBC Mod Manager → Mods → VISF → Apply Pester & Fappages UI Patch** — or run standalone **`Pester-UI-Patcher.exe`** from **[Releases](../../releases)** (takes ~0.5s, backs up `ttdb_ui.ttpf.bbc-orig`, patches only 52 unused slots with zero copyrighted Rockstar files redistributed, upgrades cleanly from stock or v1 22-slot installs, 1-click Restore anytime). Without it, both apps still run without crashing but display stock placeholder icons/card-backs.
- **Honest VISF Limitations (WIP):**
  - Pester and Fappages are available to Jason and Lucia in free roam. The contact lists change with the protagonist. Phone meetups are unavailable during missions.
  - Siren is exclusive to Lucia in free roam. Its pink bee icon works without the UI patch. Apply the existing patch to see custom portraits in Dates.
  - Pester match history and swipe deck position reset on game restart / save reload by design (zero savegame mutation).
  - Pester women spawn their real in-game 3D gym/beach ped models & outfits with skin-tone-matched nipples, areolas, and genitals, while in-scene audio uses VISF's shared native VOFX voice pool and WhatUp! meetups use text-only replies.
  - Both guests must be nearby and on foot for a trio. Jason can start one with two women. Lucia can start one with two men or two women.

---

## Building from Source

Requires Rust stable (MSVC toolchain) on Windows:

```powershell
# 1. Universal xinput1_4.dll proxy & mod loader -> loader/target/release/xinput1_4.dll
cargo build --release --manifest-path loader/Cargo.toml

# 2. Standalone mod payload DLL -> payload/target/release/bbc_mods.dll
cargo build --release --manifest-path payload/Cargo.toml

# 3. Custom Radio & Free Spotify plugin -> mods/custom-radio/target/release/custom_radio.dll
cargo build --release --manifest-path mods/custom-radio/Cargo.toml

# 4. Chainsaw Weapon (WIP) plugin -> mods/chainsaw/target/release/chainsaw.dll
cargo build --release --manifest-path mods/chainsaw/Cargo.toml

# 5. Car Trunk Wardrobe plugin -> mods/car-wardrobe/target/release/car_wardrobe.dll
cargo build --release --manifest-path mods/car-wardrobe/Cargo.toml

# 5. Standalone Mandy Skin/Areola Texture Patcher -> tools/mandy-areola-patcher/target/release/Mandy-Areola-Patcher.exe
cargo build --release --manifest-path tools/mandy-areola-patcher/Cargo.toml

# 6. Standalone Pester & Fappages UI Art Patcher -> tools/pester-ui-patcher/target/release/Pester-UI-Patcher.exe
cargo build --release --manifest-path tools/pester-ui-patcher/Cargo.toml

# 7. BBC Mod Manager -> manager/target/release/bbc-mod-manager.exe
cargo build --release --manifest-path manager/Cargo.toml
```

To package a release zip and update `manager/catalog.json`:

```powershell
gh release download v0.5.9.4 --repo Bd105/BBCVIHook -p BBCVIHook-0.5.9.4-win64.zip -O bbcvi-hook.zip
python tools/make-release.py `
  --universal `
  --hook-kit bbcvi-hook.zip `
  --loader loader/target/release/xinput1_4.dll `
  --payload payload/target/release/bbc_mods.dll `
  --plugin mods/custom-radio/target/release/custom_radio.dll `
  --plugin mods/chainsaw/target/release/chainsaw.dll `
  --plugin mods/car-wardrobe/target/release/car_wardrobe.dll `
  --plugin mods/vi-body/target/release/vi_body.dll `
  --plugin mods/lucia-emotes/target/release/lucia_emotes.dll `
  --plugin mods/salon-plus/target/release/salon_plus.dll `
  --radio-tools mods/custom-radio/tools `
  --intimacy-packs mods/intimacy/packs `
  --patch-notes PATCH-NOTES.md `
  --manager manager/target/release/bbc-mod-manager.exe `
  --manager-version 0.3.87 `
  --version 0.7.87 `
  --out dist
```

Automated builds and GitHub Releases are configured in [`.github/workflows/release.yml`](.github/workflows/release.yml) and [`.github/workflows/ci.yml`](.github/workflows/ci.yml).

---

## The Settings File (`mods.ini`)

Mod Settings saves its choices to `mods.ini` in your launcher root folder (the folder above `bin\lrp.exe` on LRP, or directly beside `vda.exe` on VDA; override with `BBC_MODS_INI`). You can edit it while the game is closed:

```ini
; Mod Settings (pause menu > Mod Settings). 1 = on, 0 = off. Written by the game.

; Custom Radio & Free Spotify
custom_radio.on = 1

; Undress, Character Swap & Wardrobe
undress.on = 1
wardrobe.mv_tab = 1

; Car Trunk Wardrobe
car_wardrobe.enabled = 1

; Classic Mode
classic_mode.free_combat = 1
classic_mode.free_karma = 1

; First Person
first_person.enabled = 1

; Chainsaw Weapon (WIP)
chainsaw.on = 1
chainsaw.auto_grant = 1
chainsaw.vfx = 1
chainsaw.rumble = 1
chainsaw.ds_triggers = 1
```

### Environment Variables

| Variable | Effect |
| --- | --- |
| `BBC_PAUSE_ENTRIES=0` | Leaves the pause menu untouched (no new entries). |
| `BBC_MODS_INI=<path>` | Custom path for `mods.ini`. |

---

## Writing a Mod

Any mod that registers switches or choices gets its own tab in **Mod Settings**:

```rust
use std::sync::atomic::{AtomicBool, Ordering};
use bbc_mods::switches::{register, Switch};

static ON: AtomicBool = AtomicBool::new(false);

pub fn install(base: usize) {
    // ... verify bytes and place hooks ...
    register(Switch {
        group: "My Mod",                 // tab name in Mod Settings
        key: "my_mod.on",                // unique mods.ini key
        label: "Enabled",
        help: "What this switch does, in one line.",
        get: || ON.load(Ordering::Acquire),
        set: |on| ON.store(on, Ordering::Release),
    });
}
```

`register` immediately applies the saved `mods.ini` value so the mod starts in the exact state the player left it.

To distribute a standalone plugin DLL that works with the universal loader, compile a `cdylib` exporting:

```rust
#[unsafe(no_mangle)]
pub extern "C" fn bbc_mod_init(base: usize, tls_index: u32) {
    // Runs on the title's main thread right before the title's entry point executes.
}
```

and drop the `.dll` into `<launcher folder>\bin\mods\` (LRP) or `<launcher folder>\mods\` (VDA).

---

## How It Works (Short Version)

- **`loader/` (`xinput1_4.dll`)**: Forwards all XInput calls to `<System32>\xinput1_4.dll` and swaps only the host runner's (`lrp.exe` or `vda.exe`, skipping GUI wrappers like `vda-launcher.exe`) IAT slot for `LoadLibraryExW` to detect the mapped title image, capture its static TLS index before redirection, and arm a one-shot entry trampoline that loads `bbc_mods.dll` (and `mods\*.dll`) right before the title executes its first instruction.
- **`src/pause_entries.rs` & `src/native_screen.rs`**: Clones the stock Settings pause entry with the title's own widget clone routine (safely clearing shared lists to prevent double-frees), detects focus when launched, and populates native tabs, toggles, and choice sliders directly from registered mods.
## Credits

### Original mod

BBC Mods was originally created by [Hyphen/ELEVEN](https://github.com/fxceless) (`fxceless`). This project is a fork of the original [bbc-mods](https://github.com/fxceless/bbc-mods) repository.

If you would like to support the original author, donations are optional:

- PayPal: [paypal.me/mdemps97](https://paypal.me/mdemps97)
- Solana: `CxTwYSmhWvukdpx4X1ngaEDWbMqghGHCtB8XfsSkQQpU`

### This fork

This fork is maintained separately by [Bd](https://github.com/Bd105) (`Bd105`). Any donations are appreciated.

- Ko-fi: [ko-fi.com/bd105](https://ko-fi.com/bd105)

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
