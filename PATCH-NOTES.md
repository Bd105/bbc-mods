## BBC Mods v0.7.12 + BBC Mod Manager v0.3.15 — Patch Notes

### Custom Radio & Free Spotify v0.2.4 (`custom_radio.dll`) — PR #11 by @Elenedeath + Polish
- **World Radio Sets (House & Gym Radios):**
  - Tune any physical house or gym radio to a custom station and hear it in-world within 25 m with smooth squared distance falloff (full loudness within 3 m), respecting the radio set's own `Y` volume control (`0.25 / 0.75 / 1.0`).
  - Getting into a vehicle cleanly hands off from the world radio set to the vehicle's own radio, while leaving other nearby world radios playing stock stations unmuted.
- **Dedicated Tiled Texture Store (`tile_store.rs`):**
  - Registers Custom Radio's own tiled texture store in GTA 6's store table (one dedicated record per custom icon ID) instead of borrowing a stock station's tile — fixes the vanishing stock station icon bug, eliminates streaming-queue crashes, and works safely with secret stations (*The Vault*) unlocked.
- **Native Radio Menu Station Name Row (`text_names.rs`):**
  - Serves custom station names directly to GTA 6's cached text handles so the station name row displays cleanly alongside the playback bar.
- **Car Radio On/Off Switch Detection & Spotify Re-Pause:**
  - Reads the live vehicle radio switch state from the emitter (`+0x3D7` and `+0x38C`) so entering your own car with the radio off no longer auto-blasts custom audio, switching the car radio off with `A` pauses cleanly and restores GTA 6's `"Off"` text, and any initial pause lost before Spotify's SMTC session connects is automatically resent.
- **Radio Wheel Polish & Filename Cleanup:**
  - Shows custom now-playing info strictly on the focused custom tile (counting unlocked secret stations like *The Vault*) and cleanly hides the playback bar/skip/times when browsing back to stock stations.
  - Cleans `_` and `(site.tld)` suffixes from local folder track filenames before splitting `"Artist - Title"`.
  - Preserved **Headphones (`play_on_foot`)** volume controls & on-foot wheel behavior and hardened tile store & cached-text vtable initialization for thread safety.
- **Live-verified in-game** on both **LARP** and **VODKA**.

### Included Mods
- **Mod Settings** v0.2.0 (`Pause Menu → Mod Settings`)
- **Custom Radio & Free Spotify** v0.2.4 (`custom_radio.dll`)
- **Undress, Character Swap & Wardrobe** v1.0.2 (`bbc_mods.dll`) + **Mandy Skin & Areola Texture Patcher**
- **Classic Mode** v0.2.2 (`bbc_mods.dll`)
- **First Person** v0.1.0 (`bbc_mods.dll`)
- **VISF — VI Sex Framework (WIP)** v0.1.5 (`bbc_mods.dll` + Fappages + 19 bundled `.panim` animations, opt-in)

### Downloads
- **`BBC-Mod-Manager.exe`** — 1-click installer, mod switcher, Mandy Skin & Areola Texture Patcher, LARP & VODKA support & 1-click switcher, LARP updater & auto-updater (recommended).
- **`Mandy-Areola-Patcher.exe`** — Standalone 1-click Mandy Skin & Areola Texture Patcher.
- **`bbc-mods-universal-0.7.12.zip`** — Universal DLL package (`bin/xinput1_4.dll`, `bin/bbc_mods.dll`, `bin/mods/custom_radio.dll`, `mods/intimacy/packs/*`, Custom Radio tools, and `PATCH-NOTES.txt`) for LARP v1.2.2+ and VODKA v0.6.3+.
- **`PATCH-NOTES.txt`** — Full patch notes for this release.
- **`catalog.json`** — Update manifest used automatically by BBC Mod Manager.
