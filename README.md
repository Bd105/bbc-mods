# bbc-mods

In-game pause-menu **Mod Settings**, gameplay mods, a universal DLL mod loader, and **BBC Mod Manager** for **[LarpCity (LARP)](https://github.com/larpcity/larp/releases)** and **[VODKA](https://github.com/skuza-oss/vodka/releases)**.

> [!IMPORTANT]
> **No Support for Third-Party Mods or Other Frameworks:** We do **not** provide support or compatibility for other mods or other people's frameworks/loaders. Do **not** ask or open issues requesting support for external mods or frameworks — it will not happen.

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
| **VI CBBE — Body Studio & Naked Wardrobe (Women Only)** (`mods/vi-body`, standalone repo: **[fxceless/VICBBE](https://github.com/fxceless/VICBBE)**) | **Women Only Edition (`v1.0.2` — Lucia, Mandy & Vicki; Jason support coming later).** Adds a native **`BODY STUDIO`** tab inside the game's Safehouse Wardrobe (instant live preset cycling, real-time 3D body sliders with in-place redraw, in-menu **Save New Preset / Save Preset / Delete Custom Preset** buttons, sculpted skin normals, per-character auto-load for Lucia, Mandy, and Vicki including world/VISF NPCs) AND a native **`Naked`** option right under **`WARDROBE → OUTFITS`** (strips all 42 clothes, underwear, footwear, hats & jewelry with built-in standalone pack streaming + `0x92f4b557` genital whitelisting for Lucia, Mandy & Vicki's exact nipples, areolas, and vaginas — stays naked in `BODY STUDIO` and on exit). Ships with a 7-preset female starter pack plus **`VI-Body-Preset-Installer.exe`** (also launchable from BBC Mod Manager) to drag & drop any Skyrim CBBE / 3BA / BHUNP / UNP / OBody `.xml` or `.zip` preset additively. **1-Click Texture Patcher:** Click **Apply Mandy Areola Patch** (or run `Mandy-Areola-Patcher.exe`) once — **required for BOTH VI CBBE and VISF** for Mandy's matching chest areolas. |
| **VISF — VI Sex Framework (WIP)** (`mods/intimacy`, standalone repo: **[fxceless/VISF](https://github.com/fxceless/VISF)**) | **Work In Progress (WIP)** native paired-animation & intimacy framework supporting **BOTH playable protagonists (Jason & Lucia — including Jason ↔ Lucia mutual intimacy & Character-Swapped Mandy & Vicki)**. **NEW in v0.1.13:** **Native Jack of Hearts Strip Club Job** (clock in as Lucia/Mandy/Vicki via native 3-choice modal with Work Outfit or Keep Current Outfit, auto-clear ambient pole dancers, solid standable/jumpable stage unlock, exact brass pole cylinder snapping from any angle with 9 grounded native pole moves, off-stage patrons throwing native 3D flying cash bills & real wallet tips, and Private Dances with fade-to-black teleport to real 2F VIP booths, lap dances, optional VISF happy endings, and fade-back return) + **Car Sex Refinements** (fixed car hood alignment, seated driver positioning, and cabin roof/backseat clearance). Also includes **Jason ↔ Lucia Mutual Intimacy**, **Club & Street Flirting ("Rizz")**, **Pester v2 (50 Unique Women, 0% Rejections + 50 AI Portraits)**, **Lucia Street Escort & Street Twerk**, **Playable Lucia Support** (6 story male contacts, **Fappages Men's Edition** with 10 male escorts, **Pester Men's Edition** with 12 male dates, skin-tone-matched male NPC genitals with 6-bone erection posing, male-to-female cunnilingus/facesitting/69 tracking, 42-slot full strip, and automatic Character-Swapped Mandy/Vicki anatomy), **Customizable KB+M & Controller Keybinds**, **Real Crib Furniture** across **15 safehouses**, **Public & Alley Walls**, **Parked Car Sex & Open Pickup Truck Beds**, **Jason's Fappages** (10 female escorts), **Mandy** (*Pipework* sink branch + Contacts & WhatUp! Bootycall), and **135 paired positions across 14 bundled `.panim` packs**. **⚠️ Compatibility Warning:** Having other mods enabled alongside VISF may potentially cause bugs or conflicts — disable other mods while using VISF if you hit any issues. **1-Click Texture Patchers:** Click **Apply Pester & Fappages UI Patch** inside BBC Mod Manager (or run `Pester-UI-Patcher.exe`) for Pester's 50 AI portraits + custom phone icons, and **Apply Mandy Areola Patch** (or `Mandy-Areola-Patcher.exe`) for Mandy's matching chest areolas. |

This repository contains no game files, assets, or executable code from the game. Every module verifies the target function bytes before patching anything and cleanly skips if bytes do not match.

---

## Launcher Support: LarpCity (LARP) & VODKA

All BBC Mods and VISF are loaded via a **universal, version-independent DLL loader** (`xinput1_4.dll` + `bbc_mods.dll`):

- **LarpCity (LARP)** (`v1.2.2+` through `v1.4+`, both **NVIDIA** and **AMD** builds): Installs into `bin\xinput1_4.dll`, `bin\bbc_mods.dll`, `bin\mods\custom_radio.dll`, `bin\mods\chainsaw.dll`, `bin\mods\vi_body.dll`, `bin\mods\car_wardrobe.dll`, `bin\mods\lucia_emotes.dll`, `mods\lucia_emotes\poses\*`, and `mods\intimacy\packs\*` without ever replacing `bin\larp.exe` — stays intact across upstream **[larpcity/larp](https://github.com/larpcity/larp/releases)** updates.
- **VODKA** (`v0.6.3–v0.7.0+` flat layout): Installs `xinput1_4.dll` and `bbc_mods.dll` beside `vodka.exe` (with `mods\custom_radio.dll`, `mods\chainsaw.dll`, `mods\vi_body.dll`, `mods\car_wardrobe.dll`, `mods\lucia_emotes.dll`, `mods\lucia_emotes\poses\*`, and `mods\intimacy\packs\*` in the VODKA root) without touching `vodka.exe` or `vodka-launcher.exe`. Works seamlessly with **VODKA Launcher**, preserves all mods across VODKA's built-in updater, and shares raw mouse input non-invasively with VODKA's aiming thread.
- **Supports extra drop-in DLL plugins** in `mods\*.dll` exporting `extern "C" fn bbc_mod_init(base: usize, tls_index: u32)`.

---

## The Easy Way: BBC Mod Manager (No Building Needed)

1. Open **[Releases](../../releases)** and download **`BBC-Mod-Manager.exe`** from the latest release.
2. Run it. *(If Windows SmartScreen warns because the exe is unsigned, click **More info → Run anyway**.)*
3. **Install** tab, Step 1: Choose **LARP** or **VODKA** — BBC Mod Manager auto-detects nearby **LARP** (`bin\larp.exe`) and **VODKA** (`vodka.exe`) folders, remembers both separately, and lets you switch between them in 1 click (or click **Browse** to pick any folder). No launcher yet? Click **Get LARP** or **Get VODKA**.
   - On **LARP**, when a newer upstream release is out on **[larpcity/larp](https://github.com/larpcity/larp/releases)**, Step 1 shows an **Update to vX.Y.Z** button that updates LARP in place while keeping your mods, `mods.ini`, `options.ini`, `launch.ps1`, saves (`data\`), and shader cache (`cache\`) intact.
   - On **VODKA**, BBC Mod Manager auto-selects `vodka-launcher.exe` (changing the Play button to **Open VODKA**), auto-detects your the Xbox title `gameDir` from `launcher-config.json` for both the 1-click **Pester & Fappages UI Art Patcher** and **Mandy Areola Patcher**, and lets VODKA Launcher's own updater handle VODKA updates while keeping all BBC mods intact.
4. Step 2: Click **Install**. The manager downloads the universal mod package (`bbc-mods-universal-*.zip`), verifies its SHA-256 checksum, and installs `xinput1_4.dll`, `bbc_mods.dll`, `custom_radio.dll`, `chainsaw.dll`, `vi_body.dll`, `car_wardrobe.dll`, `lucia_emotes.dll` (+ starter solo `.panim` poses), and VISF `.panim` animation packs into the right layout for LARP or VODKA automatically.
5. **Mods** tab: Toggle the mods you want and click **Play** (or **Open VODKA**). You can also toggle them live in-game under **Pause Menu → Mod Settings**.

- **Automatic updates**: On launch, BBC Mod Manager checks `fxceless/bbc-mods` for newer mod packs (toggleable under **Settings → Updates → Auto-update mods**) and notifies you if a newer `BBC-Mod-Manager.exe` is out (1-click self-update).
- **Undo anytime**: Click **Restore** on Step 4 to cleanly remove installed mod DLLs (`xinput1_4.dll`, `bbc_mods.dll`, `mods\custom_radio.dll`, `mods\chainsaw.dll`, `mods\vi_body.dll`, `mods\car_wardrobe.dll`, `mods\lucia_emotes.dll`). Your `mods.ini`, `custom-radios\`, `mods\lucia_emotes\poses\`, and launcher exe stay untouched.
- **Controls**: Mouse, keyboard (`↑`/`↓`/`←`/`→`, `Enter`, `Esc`, `Q`/`E` for tabs, `P` to play), or controller (D-pad / stick, `A`/`B`, `LB`/`RB`, `Start`).
- **Requirements**: Windows 10 or 11 (WebView2 runtime, pre-installed on Windows 11). Needs no administrator rights and modifies nothing outside your launcher folder.

---

## Custom Radio & Free Spotify Setup

### Easiest Way: Use the GUI Station Editor (`Edit-Radio-Stations.cmd`)

You do **not** need to edit any text files to create stations or change radio options:

1. In **BBC Mod Manager → Mods → Custom Radio & Free Spotify**, click **Edit Radio Stations** — **or** open your LARP / VODKA folder and double-click **`custom-radios\Edit-Radio-Stations.cmd`**.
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
- Mix and match freely with every native wardrobe tab (**Tops**, **Bottoms**, **Footwear**, **Accessories**) — your equipped pieces persist when switching tabs and exiting/re-opening the wardrobe.
- Can be toggled on or off anytime via **BBC Mod Manager** or **Pause Menu → Mod Settings → Undress → Mandy & Vicki Wardrobe Tab**.

### Mandy Skin & Areola Texture Patch (Required for BOTH VI CBBE & VISF)
- stock game ships Mandy's chest diffuse texture (`#988` in `data\ttdb\peds\ttdb_peds_1_3.ttpf`) without painted areolas. (Lucia and Vicki's nipples, areolas, and skin-tone-matched vaginas work automatically with zero texture patches.)
- **Required once for BOTH VI CBBE (standalone or via BBC Mod Manager) and VISF:** Open **BBC Mod Manager → Mods → VI CBBE**, **VISF**, or **Undress, Character Swap & Wardrobe** → **Mandy Skin & Areola Texture Patch** and click **Apply Mandy Areola Patch** (automatically backs up `ttdb_peds_1_3.ttpf.bbc-orig`, patches only Mandy's chest diffuse procedurally in ~1s with zero game assets redistributed, and offers 1-click **Restore Original Texture**). Apply it once and all mods share it automatically.
- **Standalone**: Download **`Mandy-Areola-Patcher.exe`** from **[Releases](../../releases)** and double-click it (or run `--status` / `--patch` / `--restore <the Xbox title folder>`).

### VISF — Pester & Fappages UI Art Patch & Honest Limitations
- **Pester & Fappages UI Art Patch (1-click, required once for custom photos/icons):** stock game `data\ttdb\ui\ttdb_ui.ttpf` does not ship Pester's 50 custom AI profile portraits or the custom circular Pester (flame) and Fappages (`"FP"`) phone icons. Open **BBC Mod Manager → Mods → VISF → Apply Pester & Fappages UI Patch** — or run standalone **`Pester-UI-Patcher.exe`** from **[Releases](../../releases)** (takes ~0.5s, backs up `ttdb_ui.ttpf.bbc-orig`, patches only 52 unused slots with zero copyrighted Rockstar files redistributed, upgrades cleanly from stock or v1 22-slot installs, 1-click Restore anytime). Without it, both apps still run without crashing but display stock placeholder icons/card-backs.
- **Honest VISF Limitations (WIP):**
  - Pester, Fappages, and Mandy Bootycall appear on Jason's smartphone during free-roam only (hidden during active missions and while playing as Lucia).
  - Pester match history and swipe deck position reset on game restart / save reload by design (zero savegame mutation).
  - Pester women spawn their real in-game 3D gym/beach ped models & outfits with skin-tone-matched nipples, areolas, and genitals, while in-scene audio uses VISF's shared native VOFX voice pool and WhatUp! meetups use text-only replies.
  - Only one companion (Pester, Fappages, or Mandy) is active at a time; running VISF alongside other mods may still cause occasional conflicts.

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
python tools/make-release.py `
  --universal `
  --loader loader/target/release/xinput1_4.dll `
  --payload payload/target/release/bbc_mods.dll `
  --plugin mods/custom-radio/target/release/custom_radio.dll `
  --plugin mods/chainsaw/target/release/chainsaw.dll `
  --plugin mods/car-wardrobe/target/release/car_wardrobe.dll `
  --radio-tools mods/custom-radio/tools `
  --intimacy-packs ../visf/packs `
  --patch-notes PATCH-NOTES.md `
  --manager manager/target/release/bbc-mod-manager.exe `
  --manager-version 0.3.19 `
  --version 0.7.19 `
  --out dist
```

Automated builds and GitHub Releases are configured in [`.github/workflows/release.yml`](.github/workflows/release.yml) and [`.github/workflows/ci.yml`](.github/workflows/ci.yml).

---

## The Settings File (`mods.ini`)

Mod Settings saves its choices to `mods.ini` in your launcher root folder (the folder above `bin\larp.exe` on LARP, or directly beside `vodka.exe` on VODKA; override with `BBC_MODS_INI`). You can edit it while the game is closed:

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

and drop the `.dll` into `<launcher folder>\bin\mods\` (LARP) or `<launcher folder>\mods\` (VODKA).

---

## How It Works (Short Version)

- **`loader/` (`xinput1_4.dll`)**: Forwards all XInput calls to `<System32>\xinput1_4.dll` and swaps only the host runner's (`larp.exe` or `vodka.exe`, skipping GUI wrappers like `vodka-launcher.exe`) IAT slot for `LoadLibraryExW` to detect the mapped title image, capture its static TLS index before redirection, and arm a one-shot entry trampoline that loads `bbc_mods.dll` (and `mods\*.dll`) right before the title executes its first instruction.
- **`src/pause_entries.rs` & `src/native_screen.rs`**: Clones the stock Settings pause entry with the title's own widget clone routine (safely clearing shared lists to prevent double-frees), detects focus when launched, and populates native tabs, toggles, and choice sliders directly from registered mods.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
