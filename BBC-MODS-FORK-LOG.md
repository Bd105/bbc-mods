# BBC Mods Fork Changes (2026-12-27)

Simplified summary for pushing to `fork` (`https://github.com/Bd105/bbc-mods.git`).
Scope: **BBC Mods suite only** (`bbc_mods.dll`, `car_wardrobe.dll`, `custom_radio.dll`). **BBC Essentials is intentionally excluded** and logged separately in `BUILD-LOG.txt`.

---

## 1. Intimacy (`bbc_mods.dll` — `pr-bbc-mods/mods/intimacy`)
- **left trigger (L2 on DualSense / LT on Xbox)-Gated On-Foot Prompts (`Hold left trigger (L2 on DualSense / LT on Xbox) + Tap Triangle face button (Y on Xbox)`):**
  - On-foot **Spend Time**, **Bed / Couch / Chair / Table / Counter / Wall**, and **Send Home** prompts stay hidden on controller until you hold **left trigger (L2 on DualSense / LT on Xbox) / Left Trigger**, then appear and trigger immediately on a **Triangle face button (Y on Xbox) / Y** tap.
  - Lowered DualSense trigger digital threshold (`90 -> 45`) and removed `BTN_LT` from input suppression so aiming/holding left trigger (L2 on DualSense / LT on Xbox) is never blocked.
  - Parked-car prompts (`[X/B]`) and KB+M controls remain unchanged.
- **DualSense Input & Phone Fixes:**
  - Masked stuck startup virtual keys (e.g. `VK_F12 / 0x7B`) until released, excluded `F12..F24` from keyboard detection, and switched KB+M mode detection to rising-edge presses so DualSense `ioPad` polling is never locked out.
  - Added **Square face button (X on Xbox)** alongside **Cross face button (A on Xbox)** and **Triangle face button (Y on Xbox)** for Fappages ad booking and Pester match messaging.
- **Weapon Holster & Exit Guard:**
  - Automatically holsters equipped weapons on scene entry (1-shot) and scene exit (immediate + 180 ms follow-up) via the script thread (`undress::script_frame` under `RVA_NATIVES_LOCK`).
  - Added `INPUT_SELECT_WEAPON` to `BTN_LB` suppression and kept `left trigger (L2 on DualSense / LT on Xbox) / right bumper (R1 on DualSense / RB on Xbox)` suppressed until exit buttons are released plus a 150 ms tail so exiting never draws a gun.
- **Modified files (`pr-bbc-mods`):**
  - `mods/intimacy/src/bootycall.rs`
  - `mods/intimacy/src/furniture.rs`
  - `mods/intimacy/src/gamepad.rs`
  - `mods/intimacy/src/lib.rs`
  - `mods/intimacy/src/mandy_sink.rs`
  - `mods/intimacy/src/prompt.rs`
  - `mods/intimacy/src/rva.rs`
  - `mods/intimacy/src/undress.rs`
- **Verified:** `cargo test -p intimacy --locked --offline` (`321 passed; 0 failed`), deployed `runtime\bin\bbc_mods.dll` (`4,185,600` bytes, SHA-256 `9F0CD522A78B5AF9D3DD2BD37D93E9FCCB3BB6A72807A83E34F89E2CBA32E393`). `switches.rs` untouched.

---

## 2. Car Trunk Wardrobe (`car_wardrobe.dll` — `pr-bbc-mods/mods/car-wardrobe`)
- **Hold to Open (`450 ms`):**
  - Kept the 3D trunk prompt visible as **`Wardrobe (Hold)`** and added a 450 ms continuous hold gate (`HoldGate`) so quick taps while stowing items in the trunk no longer open the wardrobe.
- **Modified files (`pr-bbc-mods`):**
  - `mods/car-wardrobe/src/prompt.rs`
- **Verified:** `cargo test --offline` (`3 passed; 0 failed`), deployed `runtime\mods\car_wardrobe.dll` (`193,024` bytes, SHA-256 `24238B11E726F38C22CF324F7FEBB957B6D1E4EE34D71DBF6629ED580E6E67B1`).

---

## 3. Custom Radio (`custom_radio.dll` — `mods/custom-radio`)
- **DualSense `ioPad` Support:**
  - Added RPM-safe `ioPad[0..4]` button & trigger polling (`RVA_IOPAD0 = 0x09AB_1CE0`) merged with XInput so the Radio Wheel, `right bumper (R1 on DualSense / RB on Xbox)` chords, and Phone Radio app work natively on USB HID DualSense controllers.
- **Modified files:**
  - `src\bbc-mods-host\mods\custom-radio\src\game_bridge.rs`
  - `src\bbc-mods-host\mods\custom-radio\src\radio.rs`
  - *(Note: Copy these two files into `pr-bbc-mods\mods\custom-radio\src\` if pushing all three mods from `pr-bbc-mods`.)*
- **Verified:** `cargo test --locked --offline` (`52 passed; 0 failed`), deployed `runtime\mods\custom_radio.dll` (`4,879,872` bytes, SHA-256 `1880CBDF102A5B3D0BFD98BB87EF32AA9603334EA03483578F76F153D563502C`).
