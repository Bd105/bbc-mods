"""Packs a release for BBC Mod Manager.

Universal DLL mode (recommended — works across all LARP versions v1.2.2+ without touching larp.exe):
    python tools/make-release.py --universal --loader loader/target/release/xinput1_4.dll --payload payload/target/release/bbc_mods.dll --version 0.5.0 --out release

Legacy launcher exe mode:
    python tools/make-release.py --exe <path to built launcher exe> --version 0.4.0 --out <folder>
"""

import argparse
import hashlib
import json
import pathlib
import zipfile

HERE = pathlib.Path(__file__).resolve().parent.parent


def sha256(path: pathlib.Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def write_zip_entry(z: zipfile.ZipFile, arcname: str, src: pathlib.Path) -> None:
    info = zipfile.ZipInfo(arcname, date_time=(2026, 1, 1, 0, 0, 0))
    info.compress_type = zipfile.ZIP_DEFLATED
    z.writestr(info, src.read_bytes(), compresslevel=9)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--universal", action="store_true", help="Pack universal xinput1_4.dll + bbc_mods.dll zip")
    ap.add_argument("--loader", type=pathlib.Path, help="Path to built xinput1_4.dll")
    ap.add_argument("--payload", type=pathlib.Path, help="Path to built bbc_mods.dll")
    ap.add_argument("--plugin", action="append", type=pathlib.Path, default=[], help="Bundled plugin DLL packed into bin/mods/<name>")
    ap.add_argument("--radio-tools", type=pathlib.Path, default=None, help="Directory with Edit-Radio-Stations.cmd, HOW-TO-ADD-MUSIC.txt, radio-editor.ps1")
    ap.add_argument("--intimacy-packs", type=pathlib.Path, default=None, help="Directory with VISF drop-in .panim animation packs (packed into mods/intimacy/packs/)")
    ap.add_argument("--body-presets", type=pathlib.Path, default=None, help="Directory with VI CBBE female starter preset .json files (packed into mods/body_studio/presets/)")
    ap.add_argument("--emote-poses", type=pathlib.Path, default=None, help="Directory with Lucia Emotes starter solo .panim poses & poses.json (packed into mods/lucia_emotes/poses/)")
    ap.add_argument("--preset-installer", type=pathlib.Path, default=None, help="Optional: path to VI-Body-Preset-Installer.exe (packed at zip root and copied to dist/)")
    ap.add_argument("--patch-notes", type=pathlib.Path, default=None, help="Optional patch notes file to pack as PATCH-NOTES.txt inside the zip and output alongside release assets")
    ap.add_argument("--manager", type=pathlib.Path, help="Optional: path to built bbc-mod-manager.exe for self-update")
    ap.add_argument("--manager-version", default=None, help="Manager version matching Cargo.toml, e.g. 0.2.0")
    ap.add_argument("--exe", type=pathlib.Path, help="Legacy mode: path to built launcher exe")
    ap.add_argument("--version", required=True)
    ap.add_argument("--base", default=None, help="Legacy mode: launcher version, e.g. v1.2.4")
    ap.add_argument("--out", required=True, type=pathlib.Path)
    ap.add_argument("--runtime", type=pathlib.Path, default=None, help="Legacy mode: extra runtime files under bin/")
    a = ap.parse_args()

    a.out.mkdir(parents=True, exist_ok=True)
    cat_path = HERE / "manager" / "catalog.json"
    cat = json.loads(cat_path.read_text(encoding="utf-8"))

    if a.universal:
        if not a.loader or not a.payload:
            raise SystemExit("--universal requires --loader and --payload")
        name = f"bbc-mods-universal-{a.version}.zip"
        zpath = a.out / name
        with zipfile.ZipFile(zpath, "w") as z:
            write_zip_entry(z, "bin/xinput1_4.dll", a.loader)
            write_zip_entry(z, "bin/bbc_mods.dll", a.payload)
            for plug in a.plugin:
                write_zip_entry(z, f"bin/mods/{plug.name}", plug)
            if a.radio_tools:
                cmd_f = a.radio_tools / "Edit-Radio-Stations.cmd"
                txt_f = a.radio_tools / "HOW-TO-ADD-MUSIC.txt"
                ps1_f = a.radio_tools / "radio-editor.ps1"
                if cmd_f.is_file():
                    write_zip_entry(z, "custom-radios/Edit-Radio-Stations.cmd", cmd_f)
                if txt_f.is_file():
                    write_zip_entry(z, "custom-radios/HOW-TO-ADD-MUSIC.txt", txt_f)
                if ps1_f.is_file():
                    write_zip_entry(z, "custom-radios/tools/radio-editor.ps1", ps1_f)
            if a.intimacy_packs and a.intimacy_packs.is_dir():
                for pf in sorted(a.intimacy_packs.rglob("*")):
                    if pf.is_file():
                        write_zip_entry(
                            z,
                            "mods/intimacy/packs/" + pf.relative_to(a.intimacy_packs).as_posix(),
                            pf,
                        )
            if a.body_presets and a.body_presets.is_dir():
                for pf in sorted(a.body_presets.glob("*.json")):
                    if pf.is_file():
                        write_zip_entry(z, f"mods/body_studio/presets/{pf.name}", pf)
            if a.emote_poses and a.emote_poses.is_dir():
                for pf in sorted(a.emote_poses.rglob("*")):
                    if pf.is_file():
                        write_zip_entry(
                            z,
                            "mods/lucia_emotes/poses/" + pf.relative_to(a.emote_poses).as_posix(),
                            pf,
                        )
            if a.preset_installer and a.preset_installer.is_file():
                write_zip_entry(z, a.preset_installer.name, a.preset_installer)
                dst_pi = a.out / a.preset_installer.name
                if dst_pi.resolve() != a.preset_installer.resolve():
                    dst_pi.write_bytes(a.preset_installer.read_bytes())
            if a.patch_notes and a.patch_notes.is_file():
                write_zip_entry(z, "PATCH-NOTES.txt", a.patch_notes)
        if a.patch_notes and a.patch_notes.is_file():
            (a.out / "PATCH-NOTES.txt").write_bytes(a.patch_notes.read_bytes())

        old_u = cat.get("universal")
        prev = list(old_u.get("previous", [])) if isinstance(old_u, dict) else []
        if isinstance(old_u, dict) and old_u.get("payload_sha256"):
            old_hash = old_u["payload_sha256"]
            new_hash = sha256(a.payload)
            if old_hash != new_hash:
                prev = [p for p in prev if p.get("exe_sha256") != old_hash]
                prev.insert(0, {"version": cat.get("version", "0.0.0"), "exe_sha256": old_hash})

        cat["version"] = a.version
        if a.manager and a.manager_version:
            mgr_dst = a.out / a.manager.name
            if mgr_dst.resolve() != a.manager.resolve():
                mgr_dst.write_bytes(a.manager.read_bytes())
            cat["manager"] = {
                "version": a.manager_version,
                "file": a.manager.name,
                "sha256": sha256(mgr_dst),
                "size": mgr_dst.stat().st_size,
            }
        plugins_map = {f"mods/{plug.name}": sha256(plug) for plug in a.plugin}
        cat["universal"] = {
            "file": name,
            "sha256": sha256(zpath),
            "size": zpath.stat().st_size,
            "loader_sha256": sha256(a.loader),
            "payload_sha256": sha256(a.payload),
            "plugins": plugins_map,
            "previous": prev,
        }
        text = json.dumps(cat, indent=2, ensure_ascii=False) + "\n"
        (a.out / "catalog.json").write_text(text, encoding="utf-8")
        cat_path.write_text(text, encoding="utf-8")
        print(f"{zpath}  {cat['universal']['size']} bytes  sha256 {cat['universal']['sha256']}")
        print(f"loader  sha256 {cat['universal']['loader_sha256']}")
        print(f"payload sha256 {cat['universal']['payload_sha256']}")
        return

    if not a.exe:
        raise SystemExit("Provide either --universal (--loader + --payload) or --exe")
    name = f"bbc-launcher-{a.version}.zip"
    zpath = a.out / name
    with zipfile.ZipFile(zpath, "w") as z:
        write_zip_entry(z, f"bin/{a.exe.name}", a.exe)
        if a.runtime:
            for f in sorted(a.runtime.rglob("*")):
                if f.is_file():
                    write_zip_entry(z, "bin/" + f.relative_to(a.runtime).as_posix(), f)

    old = cat.get("package")
    if old and cat.get("version") != a.version:
        prev = [p for p in cat.get("previous", []) if p["exe_sha256"] != old["exe_sha256"]]
        cat["previous"] = [{"version": cat["version"], "exe_sha256": old["exe_sha256"]}] + prev
    cat["version"] = a.version
    if a.base:
        cat["base"] = a.base
    cat["package"] = {
        "file": name,
        "sha256": sha256(zpath),
        "size": zpath.stat().st_size,
        "exe_sha256": sha256(a.exe),
    }
    text = json.dumps(cat, indent=2, ensure_ascii=False) + "\n"
    (a.out / "catalog.json").write_text(text, encoding="utf-8")
    cat_path.write_text(text, encoding="utf-8")
    print(f"{zpath}  {cat['package']['size']} bytes  sha256 {cat['package']['sha256']}")
    print(f"exe sha256 {cat['package']['exe_sha256']}")


if __name__ == "__main__":
    main()
