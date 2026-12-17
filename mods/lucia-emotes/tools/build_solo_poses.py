#!/usr/bin/env python3
"""
build_solo_poses.py — Compile starter solo female `.panim` poses for `lucia_emotes.dll`
from existing local OStim/Skyrim `.hkx` archives using VISF's verified `hkx_to_panim` retargeter.

Writes 1-actor (`rig_kind = 1`, `fr1` female) `.panim` files + `poses.json` manifest
into `C:\\Games\\gta 6\\lucia-emotes\\poses\\`, grounded cleanly onto the physical floor.
"""

import json
import os
import sys
import zipfile

VISF_INTIMACY_TOOLS = r"C:\Games\gta 6\visf\tools\intimacy"
sys.path.insert(0, VISF_INTIMACY_TOOLS)

import hkx_to_panim as H2P
from compile_pack import write_panim

SKYRIM_PACKS = r"C:\Games\gta 6\downloads\skyrim-packs"
SKYRIM_SKEL_F = r"C:\Games\gta 6\tools\intimacy\rigs\skyrim\skeleton_female.hkx"
GTA_FR1_BIND = r"C:\Games\gta 6\visf\tools\intimacy\rigs\target_fr1_bind.json"
OUT_DIR = r"C:\Games\gta 6\lucia-emotes\poses"

ANUB_ZIP = os.path.join(
    SKYRIM_PACKS,
    "Anub's animations for Ostim Standalone 101918 3.2.0 2026-12-05T06-56Z miUDjGNH7.zip",
)
NIBBLES_ZIP = os.path.join(
    SKYRIM_PACKS,
    "Nibbles' animations for Ostim Standalone 102528 3.2.0 2026-12-05T05-53Z yIjvuBxs2.zip",
)

# (output_stem, display_label, zip_path, hkx_basename, yaw_deg)
SOLO_POSES = [
    ("01_tease_sway", "Seductive Tease 1", ANUB_ZIP, "AnubsAdultTease2_1_1.hkx", 0.0),
    ("02_tease_arch", "Seductive Tease 2", ANUB_ZIP, "AnubsAdultTease2_2_1.hkx", 0.0),
    ("03_tease_kneel", "Seductive Tease 3", ANUB_ZIP, "AnubsAdultTease2_3_1.hkx", 0.0),
    ("04_tease_floor", "Seductive Tease 4", ANUB_ZIP, "AnubsAdultTease2_4_1.hkx", 0.0),
    ("05_tease_climax", "Seductive Tease 5", ANUB_ZIP, "AnubsAdultTease2_5_1.hkx", 0.0),
    ("06_solo_touch_slow", "Sensual Solo Pose 1", ANUB_ZIP, "AnubsFMast1_1_0.hkx", 0.0),
    ("07_solo_touch_arch", "Sensual Solo Pose 2", ANUB_ZIP, "AnubsFMast1_3_0.hkx", 0.0),
    ("08_solo_kneel_1", "Sensual Kneel Pose 1", ANUB_ZIP, "AnubsFMast2_1_0.hkx", 0.0),
    ("09_solo_kneel_2", "Sensual Kneel Pose 2", ANUB_ZIP, "AnubsFMast2_3_0.hkx", 0.0),
    ("10_solo_lounge_1", "Sultry Lounge Pose 1", NIBBLES_ZIP, "NibblesFingeringn_1_0.hkx", 0.0),
    ("11_solo_lounge_2", "Sultry Lounge Pose 2", NIBBLES_ZIP, "NibblesFingeringn_3_0.hkx", 0.0),
    ("12_solo_recline", "Sultry Floor Recline", NIBBLES_ZIP, "NibblesDrunkmasturbation_2_0.hkx", 0.0),
]


def load_zip_index(zip_path: str):
    zf = zipfile.ZipFile(zip_path, "r")
    idx = {}
    for nm in zf.namelist():
        if nm.lower().endswith(".hkx"):
            idx[os.path.basename(nm).lower()] = nm
    return zf, idx


def ground_solo_actor(actor: dict, gta_fr1: dict, fc: int):
    sframes = sorted(set(int(round(i * (fc - 1) / 11.0)) for i in range(12))) if fc > 1 else [0]
    fk = [H2P.eval_target_fk_frame(actor, gta_fr1, fi) for fi in sframes]
    sb = (
        "SKEL_L_Foot",
        "SKEL_R_Foot",
        "SKEL_L_Toe0",
        "SKEL_R_Toe0",
        "SKEL_L_Calf",
        "SKEL_R_Calf",
        "SKEL_Pelvis",
        "SKEL_Spine2",
    )
    min_z = min(f[b][0][2] for f in fk for b in sb if b in f)
    floor_tgt = H2P.TARGET_FLOOR_Z + 0.015
    dz = round(floor_tgt - min_z, 4)
    actor["root_offset"] = [0.0, 0.0, dz]
    actor["root_yaw"] = 0.0
    return min_z, dz


def main():
    os.makedirs(OUT_DIR, exist_ok=True)
    sky_f = H2P.load_skyrim_skeleton(SKYRIM_SKEL_F)
    with open(GTA_FR1_BIND, "r", encoding="utf-8") as f:
        gta_fr1 = json.load(f)

    zips = {}
    for zp in (ANUB_ZIP, NIBBLES_ZIP):
        if os.path.isfile(zp):
            zips[zp] = load_zip_index(zp)

    manifest = []
    for stem, label, zp, hkx_name, _yaw in SOLO_POSES:
        if zp not in zips:
            print(f"[SKIP] missing zip {zp}")
            continue
        zf, idx = zips[zp]
        key = hkx_name.lower()
        if key not in idx:
            print(f"[SKIP] missing {hkx_name} in {os.path.basename(zp)}")
            continue
        raw = zf.read(idx[key])
        res = H2P.retarget_hkx_to_actor_clip(
            raw, sky_f, gta_fr1, rig_kind=1, target_fps=30.0
        )
        actor = res["actor"]
        fps = res["fps"]
        fc = res["frame_count"]
        min_z, dz = ground_solo_actor(actor, gta_fr1, fc)
        out_file = f"{stem}.panim"
        out_path = os.path.join(OUT_DIR, out_file)
        write_panim(out_path, fps, fc, True, [actor])
        manifest.append({"file": out_file, "label": label})
        print(f"[OK] {out_file:26s} frames={fc:3d} fps={fps:.1f} minZ={min_z:+.3f} dz={dz:+.3f} ({label})")

    for zf, _ in zips.values():
        zf.close()

    with open(os.path.join(OUT_DIR, "poses.json"), "w", encoding="utf-8") as f:
        json.dump({"poses": manifest}, f, indent=2)
    print(f"\nCompiled {len(manifest)} solo .panim poses -> {OUT_DIR}")


if __name__ == "__main__":
    main()
