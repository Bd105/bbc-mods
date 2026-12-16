"use strict";

const invoke = window.__TAURI__.core.invoke;
const listen = window.__TAURI__.event.listen;
const appWindow = window.__TAURI__.window.getCurrentWindow();

const $ = (id) => document.getElementById(id);
const el = (tag, cls, text) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
};

const VISF_KEYBIND_GROUPS = [
  {
    title: "Mandy Hangout & Bootycall Prompts",
    items: [
      ["spend_time", "Spend Time With Mandy (Initiate)"],
      ["send_home", "Send Mandy Home (Dismiss)"],
      ["open_modal", "Open Choice Dialog"],
      ["quick_start", "Quick Start / Replay"],
      ["end_scene", "End Scene"],
    ],
  },
  {
    title: "Scene Controls",
    items: [
      ["next_stage", "Next Stage"],
      ["prev_stage", "Previous Stage"],
      ["next_pack", "Switch Animation Pack"],
      ["speed_up", "Speed Up"],
      ["speed_down", "Speed Down"],
      ["cycle_camera", "Cycle Camera"],
      ["cycle_outfit", "Cycle Outfit"],
    ],
  },
  {
    title: "Positioning & Erection",
    items: [
      ["kb_move_mod", "Hold to Move / Lift / Rotate Scene (WASD + Mouse)"],
      ["nudge_target", "Cycle Move Target"],
      ["nudge_forward", "Move Forward"],
      ["nudge_back", "Move Back"],
      ["nudge_left", "Move Left"],
      ["nudge_right", "Move Right"],
      ["nudge_up", "Move Up"],
      ["nudge_down", "Move Down"],
      ["nudge_rot_left", "Rotate Left"],
      ["nudge_rot_right", "Rotate Right"],
      ["nudge_reset", "Reset Position"],
      ["erect_up", "Erection Angle Up"],
      ["erect_down", "Erection Angle Down"],
    ],
  },
  {
    title: "Orbit Camera (Keyboard)",
    items: [
      ["cam_yaw_left", "Orbit Left"],
      ["cam_yaw_right", "Orbit Right"],
      ["cam_pitch_up", "Orbit Up"],
      ["cam_pitch_down", "Orbit Down"],
      ["cam_zoom_in", "Zoom In"],
      ["cam_zoom_out", "Zoom Out"],
    ],
  },
];

const VISF_PADBIND_GROUPS = [
  {
    title: "Mandy Hangout & Bootycall (Controller)",
    items: [
      ["pad_spend_time", "Spend Time With Mandy (Initiate)"],
      ["pad_send_home", "Send Mandy Home (Dismiss)"],
      ["pad_open_modal", "Open Choice Dialog"],
      ["pad_quick_start", "Quick Start / Replay"],
      ["pad_end_scene", "End Scene"],
    ],
  },
  {
    title: "Scene Controls (Controller)",
    items: [
      ["pad_next_stage", "Next Stage"],
      ["pad_prev_stage", "Previous Stage"],
      ["pad_next_pack", "Switch Animation Pack"],
      ["pad_speed_up", "Speed Up"],
      ["pad_speed_down", "Speed Down"],
      ["pad_cycle_camera", "Cycle Camera"],
      ["pad_cycle_outfit", "Cycle Outfit"],
    ],
  },
  {
    title: "Positioning & Erection (Controller)",
    items: [
      ["pad_move_mod", "Hold to Move / Lift / Rotate Scene"],
      ["pad_reset_pos", "Reset Scene Position"],
      ["pad_erect_up", "Erection Angle Up"],
      ["pad_erect_down", "Erection Angle Down"],
    ],
  },
];

const PAD_BTN_NAMES = {
  0: "A",
  1: "B",
  2: "X",
  3: "Y",
  4: "LB",
  5: "RB",
  6: "LT",
  7: "RT",
  8: "Back",
  9: "Start",
  10: "L3",
  11: "R3",
  12: "DpadUp",
  13: "DpadDown",
  14: "DpadLeft",
  15: "DpadRight",
};
// Preferred first-button ordering only when two buttons land on the exact same frame.
const PAD_MOD_PREF = new Set(["LB", "RB", "LT", "RT", "L3", "R3", "Back", "Start"]);

let kbDeviceTab = "keyboard";
let capturingKeyAction = null;
let kbCapMod = null;
let kbCapSuppressUntil = 0;
let capturingPadAction = null;
let padCapIgnore = new Set();
let padCapFirstBtn = null;
let padCapPrevDown = new Set();

function startKeyCapture(act) {
  capturingPadAction = null;
  padCapFirstBtn = null;
  if (capturingKeyAction === act) {
    capturingKeyAction = null;
    kbCapMod = null;
  } else {
    capturingKeyAction = act;
    kbCapMod = null;
  }
  render();
}

async function commitKeyBind(act, val) {
  capturingKeyAction = null;
  kbCapMod = null;
  kbCapSuppressUntil = performance.now() + 200;
  try {
    S = await call("set_visf_keybind", { action: act, value: val });
    toast(`KB+M bound ${act} → ${val}`, true);
  } catch { /* toast shown */ }
  render();
}

function domModName(e) {
  if (e.key === "Alt" || e.code === "AltLeft" || e.code === "AltRight") return "Alt";
  if (e.key === "Control" || e.code === "ControlLeft" || e.code === "ControlRight") return "Ctrl";
  if (e.key === "Shift" || e.code === "ShiftLeft" || e.code === "ShiftRight") return "Shift";
  return null;
}

function activeEventMod(e) {
  if (kbCapMod) return kbCapMod;
  if (e.altKey) return "Alt";
  if (e.ctrlKey) return "Ctrl";
  if (e.shiftKey) return "Shift";
  return null;
}

function domMouseButtonToVisf(btn) {
  if (btn === 0) return "LMB";
  if (btn === 1) return "MMB";
  if (btn === 2) return "RMB";
  if (btn === 3) return "Mouse4";
  if (btn === 4) return "Mouse5";
  return null;
}

function snapshotPadButtons() {
  const down = new Set();
  const pads = navigator.getGamepads ? navigator.getGamepads() : [];
  for (const p of pads) {
    if (!p) continue;
    for (const idxStr of Object.keys(PAD_BTN_NAMES)) {
      const i = Number(idxStr);
      const b = p.buttons[i];
      if (b && (b.pressed || ((i === 6 || i === 7) && b.value > 0.45))) {
        down.add(i);
      }
    }
  }
  return down;
}

function startPadCapture(act) {
  capturingKeyAction = null;
  if (capturingPadAction === act) {
    capturingPadAction = null;
    padCapFirstBtn = null;
    render();
    return;
  }
  capturingPadAction = act;
  padCapFirstBtn = null;
  padCapIgnore = snapshotPadButtons();
  padCapPrevDown = new Set(padCapIgnore);
  render();
}

function domCodeToVisfKey(e) {
  const c = e.code || "";
  if (/^Key[A-Z]$/.test(c)) return c.slice(3);
  if (/^Digit[0-9]$/.test(c)) return c.slice(5);
  if (/^F([1-9]|1[0-2])$/.test(c)) return c;
  if (/^Numpad[0-9]$/.test(c)) return c;
  const map = {
    Backspace: "Backspace",
    Tab: "Tab",
    Enter: "Enter",
    NumpadEnter: "Enter",
    Space: "Space",
    Insert: "Insert",
    Delete: "Delete",
    Home: "Home",
    End: "End",
    PageUp: "PageUp",
    PageDown: "PageDown",
    ArrowLeft: "Left",
    ArrowUp: "Up",
    ArrowRight: "Right",
    ArrowDown: "Down",
    NumpadDivide: "NumpadDiv",
    NumpadMultiply: "NumpadMul",
    NumpadAdd: "NumpadAdd",
    NumpadSubtract: "NumpadSub",
    NumpadDecimal: "NumpadDec",
    BracketLeft: "LeftBracket",
    BracketRight: "RightBracket",
    Equal: "Plus",
    Minus: "Minus",
    Semicolon: "Semicolon",
    Quote: "Quote",
    Comma: "Comma",
    Period: "Period",
    Slash: "Slash",
    Backslash: "Backslash",
    Backquote: "Tilde",
  };
  return map[c] || null;
}

let S = null;                 // status from the backend
let tab = "mods";
const TABS = ["mods", "install", "settings"];
let busy = false;

// Focus: every page has one or two zones; each zone is a list of items
// { el, act(), left(), right(), help, disabled }.
const nav = {
  mods: { zone: 0, idx: [0, 0] },
  install: { zone: 0, idx: [0] },
  settings: { zone: 0, idx: [0, 0] },
};
let zones = [[], []];

// ------------------------------------------------------------------ backend calls

async function call(cmd, args) {
  try {
    const r = await invoke(cmd, args || {});
    return r;
  } catch (e) {
    toast(String(e));
    throw e;
  }
}

async function refresh() {
  try { S = await invoke("get_status"); } catch (e) { toast(String(e)); return; }
  render();
}

// ------------------------------------------------------------------ helpers

function toast(text, info) {
  const t = $("toast");
  t.textContent = text;
  t.className = "toast" + (info ? " info" : "");
  t.hidden = false;
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => { t.hidden = true; }, 5200);
}

function banner(title, sub, fail) {
  const b = $("banner");
  $("banner-title").textContent = title;
  $("banner-title").className = "b-title" + (fail ? " fail" : "");
  $("banner-sub").textContent = sub || "";
  b.classList.remove("out");
  b.hidden = false;
  clearTimeout(banner.t1); clearTimeout(banner.t2);
  banner.t1 = setTimeout(() => b.classList.add("out"), 2600);
  banner.t2 = setTimeout(() => { b.hidden = true; }, 3100);
}

function confirmBox(title, text, yes, no) {
  return new Promise((resolve) => {
    $("modal-title").textContent = title;
    $("modal-text").textContent = text;
    $("modal-yes").textContent = yes || "OK";
    $("modal-no").textContent = no || "Cancel";
    $("modal").hidden = false;
    const done = (v) => { $("modal").hidden = true; $("modal-yes").onclick = $("modal-no").onclick = null; confirmBox.open = null; resolve(v); };
    $("modal-yes").onclick = () => done(true);
    $("modal-no").onclick = () => done(false);
    confirmBox.open = done;
  });
}

function needsPesterPatch() {
  return !!(
    S &&
    S.root &&
    S.installed &&
    switchOn("intimacy.enabled", false) &&
    S.pester_patch &&
    S.pester_patch.state !== "patched"
  );
}

function goToVisfTab() {
  const mods = modsWithSwitches();
  const idx = mods.findIndex((m) => m.id === "intimacy");
  if (idx >= 0) {
    nav.mods.idx[0] = idx;
    nav.mods.zone = 1;
  }
  tab = "mods";
  render();
  const sec = document.getElementById("pester-patch-section");
  if (sec) sec.scrollIntoView({ behavior: "smooth", block: "center" });
}

function renderPesterWarning(noticeEl, onVisfCard) {
  const txt = el(
    "span",
    "notice-text clickable",
    "Pester & Fappages UI Art Patch isn't applied yet — Pester will show placeholder cards & icons until patched."
  );
  txt.title = "Click to jump to VISF → Pester & Fappages UI Art Patch";
  txt.onclick = goToVisfTab;
  const actions = el("div", "notice-actions");
  if (!onVisfCard) {
    const goBtn = el("button", null, "Open VISF");
    goBtn.disabled = busy;
    goBtn.onclick = goToVisfTab;
    actions.append(goBtn);
  }
  const applyBtn = el("button", "primary", busy ? "Patching…" : "Apply Now");
  applyBtn.disabled = busy || S.running || (S.pester_patch && S.pester_patch.state === "unknown");
  applyBtn.onclick = () => applyPesterPatch(true);
  actions.append(applyBtn);
  noticeEl.append(txt, actions);
  noticeEl.hidden = false;
}

function modsWithSwitches() { return S ? S.catalog.mods : []; }

function switchOn(key, defaultOn) {
  if (!S) return !!defaultOn;
  if (Object.prototype.hasOwnProperty.call(S.switches, key)) return !!S.switches[key];
  return !!defaultOn;
}

function labelOf(key) {
  for (const m of modsWithSwitches()) for (const s of m.switches) if (s.key === key) return s.label;
  return key;
}

function modValue(m) {
  if (m.always_on) return S.installed ? { text: "Included", on: true } : { text: "Not installed", on: false };
  const n = m.switches.filter((s) => switchOn(s.key, s.default_on)).length;
  if (n === 0) return { text: "Off", on: false };
  if (n === m.switches.length) return { text: "On", on: true };
  return { text: `${n} of ${m.switches.length} on`, on: true };
}

// ------------------------------------------------------------------ render

function render() {
  if (!S) return;
  document.querySelectorAll(".tabs button").forEach((b) => b.classList.toggle("active", b.dataset.tab === tab));
  document.querySelectorAll(".page").forEach((p) => p.classList.toggle("active", p.id === "page-" + tab));
  renderChip();
  if (tab === "mods") renderMods();
  if (tab === "install") renderInstall();
  if (tab === "settings") renderSettings();
  renderPlay();
  applyFocus();
}

function renderChip() {
  const c = $("chip");
  c.replaceChildren();
  if (!S.root) { c.className = "chip bad"; c.append("Launcher folder not picked"); return; }
  const fam = S.launcher && S.launcher.family && S.launcher.family !== "Other" ? S.launcher.family + " · " : "";
  if (S.legacy_compiled_exe) { c.className = "chip warn"; c.append(fam, "Needs stock ", el("b", null, "larp.exe")); return; }
  const modeTag = S.install_mode === "universal" ? " (Universal)" : "";
  if (S.installed && S.up_to_date) { c.className = "chip ok"; c.append(fam, "Mod support ", el("b", null, "v" + S.installed + modeTag)); return; }
  if (S.installed) { c.className = "chip warn"; c.append(fam, "Update ready ", el("b", null, "v" + S.catalog.version)); return; }
  c.className = "chip bad"; c.append(fam, "Mod support not installed");
}

function renderPlay() {
  const p = $("btn-play");
  p.classList.toggle("running", !!S.running);
  const isVodkaGui = S.launcher && S.launcher.family === "VODKA" && S.start && S.start.toLowerCase() === "vodka-launcher.exe";
  p.firstElementChild.textContent = S.running ? "Running" : (isVodkaGui ? "Open VODKA" : "Play");
  p.disabled = !S.root || !S.start || S.running || busy;
}

function renderMods() {
  const notice = $("mods-notice");
  notice.replaceChildren();
  notice.hidden = true;
  const goInstall = (label) => { const b = el("button", null, label); b.onclick = () => setTab("install"); return b; };
  if (!S.root) {
    notice.append(el("span", null, "First, show the manager where your launcher is."), goInstall("Set up"));
    notice.hidden = false;
  } else if (S.legacy_compiled_exe) {
    const fixBtn = el("button", null, "Install Stock LARP");
    fixBtn.onclick = () => installStockLarp();
    notice.append(
      el("span", null, "Your bin\\larp.exe has older compiled-in mods, which blocks new Universal mods (like Custom Radio). Swap in stock larp.exe (keeps mods, custom radios & saves):"),
      fixBtn
    );
    notice.hidden = false;
  } else if (!S.installed) {
    notice.append(el("span", null, "Mod support isn't installed yet, so these switches do nothing in game."), goInstall("Install"));
    notice.hidden = false;
  } else if (S.manager_update_available && S.catalog.manager) {
    const u = el("button", null, `Update Manager to v${S.catalog.manager.version}`);
    u.onclick = updateManager;
    notice.append(el("span", null, `BBC Mod Manager v${S.catalog.manager.version} is available.`), u);
    notice.hidden = false;
  } else if (S.installed && !S.up_to_date && !S.running && (!S.launcher || S.launcher.ok)) {
    const u = el("button", null, `Update Mods to v${S.catalog.version}`);
    u.onclick = install;
    notice.append(
      el("span", null, `Your installed mod files are outdated (missing newer mods/fixes). Update to v${S.catalog.version}:`),
      u
    );
    notice.hidden = false;
  } else if (S.running) {
    notice.append(el("span", null, "The game is running. Change mods in the pause menu › Mod Settings, or close the game to change them here."));
    notice.hidden = false;
  } else if (needsPesterPatch()) {
    const curMod = modsWithSwitches()[Math.min(nav.mods.idx[0], Math.max(0, modsWithSwitches().length - 1))];
    renderPesterWarning(notice, !!(curMod && curMod.id === "intimacy"));
  }

  const mods = modsWithSwitches();
  const n = nav.mods;
  n.idx[0] = Math.min(n.idx[0], mods.length - 1);
  const list = $("modlist");
  list.replaceChildren();
  zones = [[], []];
  mods.forEach((m, i) => {
    const r = el("div", "row" + (i === n.idx[0] ? " selected" : ""));
    r.append(el("span", "name", m.name));
    if (m.tag) r.append(el("span", "tag", m.tag));
    const v = modValue(m);
    r.append(el("span", "val" + (v.on ? " on" : ""), v.text));
    r.onclick = () => { n.zone = 0; n.idx[0] = i; n.idx[1] = 0; render(); };
    list.append(r);
    zones[0].push({
      el: r,
      help: m.description,
      act: () => { if (mods[i].switches.length) { n.zone = 1; n.idx[1] = 0; render(); } },
      right: () => { if (mods[i].switches.length) { n.zone = 1; n.idx[1] = 0; render(); } },
      select: () => { n.idx[0] = i; n.idx[1] = 0; render(); },
    });
  });

  const m = mods[n.idx[0]];
  const d = $("moddetail");
  d.replaceChildren();
  if (!m) return;
  const hero = el("div", "hero" + (m.always_on ? " menu" : ""));
  hero.append(el("h1", null, m.name), el("div", "meta", `v${m.version}  ·  ${m.tag || "MOD"}`));
  d.append(hero, el("div", "desc", m.description));
  if (m.always_on) {
    d.append(el("div", "included", S.installed
      ? "Included with mod support. Press ESC in game: you'll find it below Settings."
      : "Comes with mod support: install it on the Install tab."));
    return;
  }
  d.append(el("div", "section-title", "Switches"));
  const box = el("div", "switches changer");
  m.switches.forEach((s, j) => {
    const needsOff = s.needs && !switchOn(s.needs);
    const locked = S.running || !S.root;
    const r = el("div", "row" + (needsOff ? " disabled" : ""));
    r.append(el("span", "name", s.label));
    if (needsOff) r.append(el("span", "needs", "Needs " + labelOf(s.needs)));
    const on = switchOn(s.key, s.default_on);
    r.append(el("span", "val" + (on ? " on" : ""), on ? "On" : "Off"));
    const toggle = async (want) => {
      if (needsOff || locked) {
        if (S.running) toast("Close the game first, or use the pause menu › Mod Settings.");
        else if (!S.root) toast("Pick your launcher folder first (Install tab).");
        else toast(`Turn on ${labelOf(s.needs)} first.`);
        return;
      }
      const to = want === undefined ? !on : want;
      if (to === on) return;
      S = await call("set_switch", { key: s.key, on: to });
      render();
      if (s.key === "intimacy.enabled" && to === true && needsPesterPatch()) {
        const applyNow = await confirmBox(
          "Apply Pester & Fappages UI Art Patch?",
          "VISF is now ON, but the Pester & Fappages UI Art Patch isn't applied yet. Without it, Pester shows stock placeholder cards & icons instead of the 20 AI portraits and custom Pester/Fappages phone icons.\n\nApply it now (~0.4 seconds, backs up ttdb_ui.ttpf.bbc-orig automatically)?",
          "Apply Now",
          "Later"
        );
        if (applyNow) await applyPesterPatch(true);
      }
    };
    r.onclick = () => { n.zone = 1; n.idx[1] = j; toggle(); };
    box.append(r);
    zones[1].push({ el: r, help: s.help, act: () => toggle(), left: () => toggle(false), right: () => toggle(true), disabled: needsOff });
  });
  d.append(box);
  if (m.id === "custom-radio") {
    d.append(el("div", "section-title", "Station Editor"));
    const actions = el("div", "actions-row");
    const editBtn = el("button", "btn primary", "Edit Radio Stations");
    editBtn.disabled = !S.root;
    const openEditor = async () => {
      if (!S.root) { toast("Pick your launcher folder first (Install tab)."); return; }
      try {
        await call("open_radio_editor");
        toast("Opened Custom Radio Station Editor.", true);
      } catch { /* toast shown */ }
    };
    editBtn.onclick = openEditor;
    actions.append(editBtn);
    zones[1].push({
      el: editBtn,
      help: "Opens Edit-Radio-Stations.cmd to add YouTube playlists, Local Music folders, and view Free Spotify setup (no text editing needed).",
      act: openEditor,
      disabled: !S.root,
    });
    const dirBtn = el("button", "btn", "Open custom-radios folder");
    dirBtn.disabled = !S.root;
    const openDir = async () => {
      if (!S.root) { toast("Pick your launcher folder first (Install tab)."); return; }
      await call("open_radio_folder");
    };
    dirBtn.onclick = openDir;
    actions.append(dirBtn);
    zones[1].push({
      el: dirBtn,
      help: "Opens your custom-radios folder in Explorer to drop MP3/WAV/FLAC songs or edit stations.ini.",
      act: openDir,
      disabled: !S.root,
    });
    d.append(actions);
  }
  if (m.id === "vi-body") {
    d.append(el("div", "section-title", "CBBE / HIMBO / BodySlide Preset Installer"));
    const actions = el("div", "actions-row");
    const instBtn = el("button", "btn primary", "Open Preset Installer");
    instBtn.disabled = !S.root;
    const openInstaller = async () => {
      if (!S.root) { toast("Pick your launcher folder first (Install tab)."); return; }
      try {
        await call("open_body_preset_installer");
        toast("Opened VI Body Preset Installer.", true);
      } catch { /* toast shown */ }
    };
    instBtn.onclick = openInstaller;
    actions.append(instBtn);
    zones[1].push({
      el: instBtn,
      help: "Opens VI-Body-Preset-Installer.exe to drag & drop Skyrim CBBE / 3BA / BHUNP / UNP / HIMBO / OBody .xml or .zip presets (adds onto your installed library without overwriting).",
      act: openInstaller,
      disabled: !S.root,
    });
    const dirBtn = el("button", "btn", "Open presets folder");
    dirBtn.disabled = !S.root;
    const openDir = async () => {
      if (!S.root) { toast("Pick your launcher folder first (Install tab)."); return; }
      await call("open_body_presets_folder");
    };
    dirBtn.onclick = openDir;
    actions.append(dirBtn);
    zones[1].push({
      el: dirBtn,
      help: "Opens mods/body_studio/presets in Explorer.",
      act: openDir,
      disabled: !S.root,
    });
    d.append(actions);
  }
  if (m.id === "intimacy") {
    const warn = el("div", "patch-card warn");
    warn.append(el(
      "div",
      "patch-status",
      "WIP Compatibility Notice: Having other mods enabled alongside VISF may potentially cause bugs or conflicts. If you run into issues, disable other mods while using VISF. More partners and options are coming in future updates."
    ));
    warn.append(el(
      "div",
      "patch-path",
      "Mandy Body & Pester UI Art: VISF automatically equips Mandy's skin-tone-matched vagina & nipples at runtime — click the 1-click patchers below for Pester's 20 AI portraits + custom Pester/Fappages phone icons and Mandy's matching chest areolas."
    ));
    d.append(warn);

    const pp = S.pester_patch || { state: "not_set", game_dir: null, ttpf_path: null, backup: false, detail: "" };
    const pTitle = el("div", "section-title", "Pester & Fappages UI Art Patch");
    pTitle.id = "pester-patch-section";
    d.append(pTitle);
    const pCard = el("div", "patch-card " + (pp.state === "patched" ? "ok" : pp.state === "stock" ? "warn" : pp.state === "unknown" ? "bad" : ""));
    const pStatusText = pp.state === "patched"
      ? "Patched — 20 Pester AI profile portraits + custom Pester (flame) & Fappages (\"FP\") phone icons installed."
      : pp.state === "stock"
        ? "Not patched — stock game has placeholder icons/cards. Click Apply below (takes ~0.4s, backs up original automatically)."
        : pp.detail || "Pick your the Xbox title game folder to patch Pester portraits & custom phone app icons.";
    pCard.append(el("div", "patch-status", pStatusText));
    if (pp.game_dir) {
      pCard.append(el("div", "patch-path", pp.game_dir));
    }
    d.append(pCard);

    const pActions = el("div", "actions-row");
    if (pp.state !== "patched") {
      const pApplyBtn = el("button", "btn primary", busy ? "Patching…" : "Apply Pester & Fappages UI Patch");
      pApplyBtn.disabled = busy || S.running || pp.state === "unknown";
      pApplyBtn.onclick = () => applyPesterPatch(false);
      pActions.append(pApplyBtn);
      zones[1].push({
        el: pApplyBtn,
        help: "Backs up data\\ttdb\\ui\\ttdb_ui.ttpf (.bbc-orig) and patches ONLY 22 unused slots with 20 Pester AI portraits + custom Pester & Fappages phone icons.",
        act: () => applyPesterPatch(false),
        disabled: pApplyBtn.disabled,
      });
    } else if (pp.backup) {
      const pRestBtn = el("button", "btn", busy ? "Restoring…" : "Restore Original UI Archive");
      pRestBtn.disabled = busy || S.running;
      pRestBtn.onclick = restorePesterPatch;
      pActions.append(pRestBtn);
      zones[1].push({
        el: pRestBtn,
        help: "Restores the untouched stock ttdb_ui.ttpf from ttdb_ui.ttpf.bbc-orig.",
        act: restorePesterPatch,
        disabled: pRestBtn.disabled,
      });
    }
    d.append(pActions);
  }
  if (m.id === "undress-wardrobe" || m.id === "intimacy" || m.id === "vi-body") {
    const mp = S.mandy_patch || { state: "not_set", game_dir: null, ttpf_path: null, backup: false, detail: "" };
    d.append(el("div", "section-title", "Mandy Skin & Areola Texture Patch"));
    const card = el("div", "patch-card " + (mp.state === "patched" ? "ok" : mp.state === "stock" ? "warn" : mp.state === "unknown" ? "bad" : ""));
    const statusText = mp.state === "patched"
      ? "Patched — Mandy's chest skin has tone-matched rosy-tan areolas."
      : mp.state === "stock"
        ? "Not patched — stock game has no painted areolas on Mandy. Click Apply below (backs up original automatically)."
        : mp.detail || "Pick your the Xbox title game folder to patch Mandy's chest texture.";
    card.append(el("div", "patch-status", statusText));
    if (mp.game_dir) {
      card.append(el("div", "patch-path", mp.game_dir));
    }
    d.append(card);

    const actions = el("div", "actions-row");
    if (mp.state !== "patched") {
      const applyBtn = el("button", "btn primary", busy ? "Patching…" : "Apply Mandy Areola Patch");
      applyBtn.disabled = busy || S.running || mp.state === "unknown";
      applyBtn.onclick = applyMandyPatch;
      actions.append(applyBtn);
      zones[1].push({
        el: applyBtn,
        help: "Backs up data\\ttdb\\peds\\ttdb_peds_1_3.ttpf (.bbc-orig) and patches ONLY Mandy's chest diffuse (#988) with rosy-tan areolas.",
        act: applyMandyPatch,
        disabled: applyBtn.disabled,
      });
    } else if (mp.backup) {
      const restBtn = el("button", "btn", busy ? "Restoring…" : "Restore Original Texture");
      restBtn.disabled = busy || S.running;
      restBtn.onclick = restoreMandyPatch;
      actions.append(restBtn);
      zones[1].push({
        el: restBtn,
        help: "Restores the untouched stock ttdb_peds_1_3.ttpf from ttdb_peds_1_3.ttpf.bbc-orig.",
        act: restoreMandyPatch,
        disabled: restBtn.disabled,
      });
    }
    const dirBtn = el("button", "btn", mp.game_dir ? "Change the Xbox title Folder" : "Pick the Xbox title Folder");
    dirBtn.disabled = busy || S.running;
    dirBtn.onclick = pickGameDir;
    actions.append(dirBtn);
    zones[1].push({
      el: dirBtn,
      help: "Pick your the Xbox title game folder (the folder containing data\\ttdb\\peds\\ttdb_peds_1_3.ttpf).",
      act: pickGameDir,
      disabled: dirBtn.disabled,
    });
    d.append(actions);
  }
  if (m.id === "intimacy") {
    const kb = S.visf_keybinds || {
      preset: "default",
      pad_preset: "standard",
      controller_swap_modifiers: false,
      keys: {},
      pad: {},
      ini_path: null,
    };
    d.append(el("div", "section-title", "VISF Controls & Keybinds (Live Hot-Reload)"));
    const kbCard = el("div", "patch-card");

    const devRow = el("div", "launcher-switch");
    [
      ["keyboard", "Keyboard + Mouse"],
      ["controller", "Controller (Xbox / PlayStation)"],
    ].forEach(([did, dlbl]) => {
      const db = el("button", "pill-btn" + (kbDeviceTab === did ? " active" : ""), dlbl);
      db.onclick = () => {
        kbDeviceTab = did;
        capturingKeyAction = null;
        kbCapMod = null;
        capturingPadAction = null;
        padCapFirstBtn = null;
        render();
      };
      devRow.append(db);
    });
    kbCard.append(devRow);

    const isPromptCapture = capturingKeyAction === "spend_time" || capturingKeyAction === "send_home";
    const promptKeyList = (kb.prompt_keys && kb.prompt_keys.length)
      ? kb.prompt_keys.join(", ")
      : "F, Space, Shift, R, Tab, Q, RMB, LMB, Ctrl, C, E, Up, Down, Left, V";
    kbCard.append(el(
      "div",
      "patch-status",
      capturingKeyAction
        ? (isPromptCapture
            ? `Native prompt keycap bind — press or combine keys from your bindings.ini (${promptKeyList}) (Esc to cancel)...`
            : "Press a key, hold Alt/Ctrl/Shift + key, click RMB/MMB/Mouse4/Mouse5, or scroll wheel (Esc to cancel)...")
        : capturingPadAction
          ? "Tap any button for a singular bind, or hold any button + press a second for a combo (Esc to cancel)..."
          : kbDeviceTab === "controller"
            ? "Pick a controller preset or click any bind below — tap one button (e.g. Y) or hold one + press another for any combo (e.g. LB+Y, LT+X, L3+Y). Saves to intimacy-keys.ini and applies live in-game."
            : "Pick a KB+M preset or click any bind below — tap a key, hold Ctrl/Shift/Alt + key for a combo (e.g. Ctrl+E, Ctrl+R), click Mouse4/Mouse5/MMB/RMB, or scroll wheel. Spend Time & Send Home use native bindings.ini keycap icons."
    ));
    if (kb.ini_path) {
      kbCard.append(el("div", "patch-path", kb.ini_path));
    }

    if (kbDeviceTab === "keyboard") {
      const presetRow = el("div", "launcher-switch");
      [
        ["default", "Default (Full KB)"],
        ["tkl", "TKL / 60% (No Numpad)"],
        ["vodka_safe", "VODKA-Safe (No F7/F10)"],
        ["vodka_tkl", "VODKA + TKL"],
      ].forEach(([pid, plbl]) => {
        const pb = el("button", "pill-btn" + (kb.preset === pid ? " active" : ""), plbl);
        pb.disabled = !S.root || busy;
        pb.onclick = async () => {
          capturingKeyAction = null;
          kbCapMod = null;
          capturingPadAction = null;
          try { S = await call("apply_visf_keybind_preset", { preset: pid }); toast(`Applied ${plbl} keybinds.`, true); } catch { return; }
          render();
        };
        presetRow.append(pb);
      });
      kbCard.append(presetRow);

      VISF_KEYBIND_GROUPS.forEach((grp) => {
        kbCard.append(el("div", "det-label", grp.title));
        const grid = el("div", "kb-grid");
        grp.items.forEach(([act, lbl]) => {
          const row = el("div", "kb-row");
          row.append(el("span", "kb-lbl", lbl));
          const isCap = capturingKeyAction === act;
          const curVal = (kb.keys && kb.keys[act]) || "None";
          const isPromptDefault = (act === "spend_time" || act === "send_home") && curVal === "None";
          const capText = kbCapMod ? `${kbCapMod}+… (or release)` : "Press key / mouse…";
          const displayVal = isCap ? capText : (isPromptDefault ? "Game Prompt" : curVal);
          const kbtn = el("button", "kb-btn" + (isCap ? " capturing" : ""), displayVal);
          kbtn.disabled = !S.root || busy;
          kbtn.onclick = () => startKeyCapture(act);
          const clr = el("button", "kb-clear", "×");
          clr.title = isPromptDefault ? "Already using Game Prompt" : "Reset to None / Game Prompt";
          clr.disabled = !S.root || busy || curVal === "None";
          clr.onclick = async () => {
            capturingKeyAction = null;
            kbCapMod = null;
            try { S = await call("set_visf_keybind", { action: act, value: "None" }); } catch { return; }
            render();
          };
          row.append(kbtn, clr);
          grid.append(row);
        });
        kbCard.append(grid);
      });
    } else {
      const padPresetRow = el("div", "launcher-switch");
      [
        [false, "standard", "Standard (LB Actions / RB Move)"],
        [true, "swapped", "Swapped (RB Actions / LB Move)"],
      ].forEach(([swapVal, pid, plbl]) => {
        const pb = el("button", "pill-btn" + (kb.pad_preset === pid ? " active" : ""), plbl);
        pb.disabled = !S.root || busy;
        pb.onclick = async () => {
          capturingKeyAction = null;
          kbCapMod = null;
          capturingPadAction = null;
          padCapFirstBtn = null;
          try { S = await call("set_visf_controller_swap", { swap: swapVal }); toast(`Applied ${plbl} controller binds.`, true); } catch { return; }
          render();
        };
        padPresetRow.append(pb);
      });
      kbCard.append(padPresetRow);

      VISF_PADBIND_GROUPS.forEach((grp) => {
        kbCard.append(el("div", "det-label", grp.title));
        const grid = el("div", "kb-grid");
        grp.items.forEach(([act, lbl]) => {
          const row = el("div", "kb-row");
          row.append(el("span", "kb-lbl", lbl));
          const isCap = capturingPadAction === act;
          const curVal = (kb.pad && kb.pad[act]) || "None";
          const isPromptDefault = (act === "pad_spend_time" || act === "pad_send_home") && curVal === "None";
          const capText = padCapFirstBtn ? `${padCapFirstBtn}+… (or release)` : "Press button…";
          const displayVal = isCap ? capText : (isPromptDefault ? "Game Prompt" : curVal);
          const pbtn = el("button", "kb-btn" + (isCap ? " capturing" : ""), displayVal);
          pbtn.disabled = !S.root || busy;
          pbtn.onclick = () => startPadCapture(act);
          const clr = el("button", "kb-clear", "×");
          clr.title = isPromptDefault ? "Already using Game Prompt" : "Reset to None / Game Prompt";
          clr.disabled = !S.root || busy || curVal === "None";
          clr.onclick = async () => {
            capturingPadAction = null;
            padCapFirstBtn = null;
            try { S = await call("set_visf_padbind", { action: act, value: "None" }); } catch { return; }
            render();
          };
          row.append(pbtn, clr);
          grid.append(row);
        });
        kbCard.append(grid);
      });
    }
    d.append(kbCard);
  }
}

function renderInstall() {
  const n = nav.install;
  zones = [[], []];
  const iNotice = $("install-notice");
  if (iNotice) {
    iNotice.replaceChildren();
    iNotice.hidden = true;
    if (needsPesterPatch() && !S.running) {
      renderPesterWarning(iNotice, false);
    }
  }
  // Step 1
  const detected = Array.isArray(S.detected_launchers) ? S.detected_launchers : [];
  const larpDet = detected.find((d) => d.family === "LARP");
  const vodkaDet = detected.find((d) => d.family === "VODKA");
  const activeFam = S.launcher && S.launcher.family ? S.launcher.family : "";
  const bLarp = $("btn-use-larp");
  const bVodka = $("btn-use-vodka");
  bLarp.classList.toggle("active", activeFam === "LARP");
  bVodka.classList.toggle("active", activeFam === "VODKA");
  bLarp.textContent = larpDet ? `LARP (${larpDet.folder_name})` : "LARP (Browse...)";
  bVodka.textContent = vodkaDet ? `VODKA (${vodkaDet.folder_name})` : "VODKA (Browse...)";
  bLarp.disabled = busy || S.running;
  bVodka.disabled = busy || S.running;
  bLarp.onclick = () => (larpDet ? selectLauncher(larpDet.path) : pickFolder());
  bVodka.onclick = () => (vodkaDet ? selectLauncher(vodkaDet.path) : pickFolder());

  const detBox = $("launcher-detected");
  detBox.replaceChildren();
  if (detected.length > 1) {
    detBox.hidden = false;
    detBox.append(el("span", "det-label", "Detected:"));
    detected.forEach((d) => {
      const cb = el("button", "det-chip" + (d.active ? " active" : ""), `${d.label} · ${d.folder_name}`);
      cb.title = d.path;
      cb.disabled = busy || S.running || d.active;
      cb.onclick = () => selectLauncher(d.path);
      detBox.append(cb);
    });
  } else {
    detBox.hidden = true;
  }

  $("root-path").textContent = S.root || "Not picked yet";
  $("step1").classList.toggle("done", !!S.root);
  $("btn-pick").textContent = S.root ? "Change" : "Browse";
  const ls = $("larp-state");
  const ubtn = $("btn-update-larp");
  if (S.larp_update) {
    ls.hidden = false;
    if (S.legacy_compiled_exe) {
      ls.textContent = `Older compiled-in modded larp.exe detected — click Install Stock LARP (v${S.larp_update.latest}) so Universal mods like Custom Radio load properly (keeps mods, custom radios & saves).`;
      ls.className = "state warn";
      ubtn.hidden = false;
      ubtn.textContent = `Install Stock v${S.larp_update.latest}`;
      ubtn.disabled = busy || S.running || !S.larp_update.asset_name;
    } else if (S.larp_update.available) {
      ls.textContent = `LARP v${S.larp_update.current} installed — v${S.larp_update.latest} is out (updates LARP while keeping your mods, custom radios & saves).`;
      ls.className = "state warn";
      ubtn.hidden = false;
      ubtn.textContent = `Update to v${S.larp_update.latest}`;
      ubtn.disabled = busy || S.running || !S.larp_update.asset_name;
    } else {
      ls.textContent = `LARP v${S.larp_update.current} — up to date with larpcity/larp.`;
      ls.className = "state ok";
      ubtn.hidden = true;
    }
  } else if (S.launcher && S.launcher.family === "VODKA") {
    ls.hidden = false;
    const vv = S.launcher.version ? ` v${S.launcher.version}` : "";
    ls.textContent = `VODKA${vv} detected — use VODKA Launcher for VODKA updates & launching (your BBC mods stay intact automatically).`;
    ls.className = "state ok";
    ubtn.hidden = true;
  } else {
    ls.hidden = true;
    ubtn.hidden = true;
  }
  // Step 2
  const st = $("install-state");
  let btn = "Install";
  const blocked = S.launcher && !S.launcher.ok;
  const isVodka = S.launcher && S.launcher.family === "VODKA";
  const modeLabel = S.install_mode === "universal"
    ? (isVodka ? " (Universal DLL — survives VODKA updates)" : " (Universal DLL — survives LARP updates)")
    : "";
  if (!S.root) { st.textContent = "Pick your launcher folder first."; st.className = "state"; }
  else if (blocked && !S.installed) { st.textContent = S.launcher.message; st.className = "state bad"; }
  else if (S.legacy_compiled_exe) { st.textContent = "Older compiled-in modded larp.exe is still in bin\\ — click Install/Update (restores backup) or Install Stock LARP in Step 1 so Custom Radio loads."; st.className = "state warn"; btn = "Update"; }
  else if (S.installed && S.up_to_date) { st.textContent = `Installed: v${S.installed}${modeLabel}. You're all set.`; st.className = "state ok"; btn = "Reinstall"; }
  else if (S.installed === "mismatch") { st.textContent = "Installed mod exe does not match this LARP version. Update or install universal mod support."; st.className = "state warn"; btn = "Update"; }
  else if (S.installed === "outdated" || S.installed === "custom") { st.textContent = `Outdated mod files installed${modeLabel}. Update to v${S.catalog.version} to get all latest mods & fixes.`; st.className = "state warn"; btn = "Update"; }
  else if (S.installed) { st.textContent = `v${S.installed}${modeLabel} installed. v${S.catalog.version} is out.`; st.className = "state warn"; btn = "Update"; }
  else if (S.backup) { st.textContent = "Not installed: the launcher exe in place is stock (or changed by a launcher update)."; st.className = "state warn"; }
  else { st.textContent = "Not installed."; st.className = "state"; }
  $("step2").classList.toggle("done", !!S.installed && !!S.up_to_date);
  $("btn-install").textContent = btn;
  $("btn-install").disabled = !S.root || busy || S.running || blocked;
  // Local .zip manual install link is shown once a valid folder is picked (works offline / custom builds).
  $("btn-zip").hidden = !S.root;
  $("btn-zip").disabled = !S.root || busy || S.running;
  const found = S.launcher && S.launcher.ok ? S.launcher.message + " " : "";
  $("btn-getlarp").hidden = !blocked;
  const baseDesc = !S.root
    ? "Downloads and installs mod support automatically from github.com/fxceless/bbc-mods."
    : blocked
      ? ""
      : S.launcher && S.launcher.universal
        ? (isVodka
            ? "Leaves vodka.exe untouched so future VODKA updates keep your mods working."
            : "Leaves bin\\larp.exe untouched so future LARP updates keep your mods working.")
        : "Original files are backed up in bbc-backup first so you can restore anytime.";
  $("install-hint").textContent = `${found}${baseDesc}`.trim();
  // Step 3/4
  $("step3").classList.toggle("done", !!S.installed && Object.values(S.switches).some(Boolean));
  $("btn-restore").disabled = !S.backup || busy || S.running;

  const steps = [
    { el: $("step1"), btn: ubtn.hidden ? $("btn-pick") : ubtn, help: ubtn.hidden ? "Show the manager the LARP or VODKA folder you play from." : "Updates LARP directly from larpcity/larp while keeping mods, launch.ps1/series-x.cmd/options.ini settings, custom radios, saves and shader cache intact." },
    { el: $("step2"), btn: $("btn-install"), help: blockedHelp() || "Installs mod support into your LARP or VODKA folder. Universal mode works across LARP and VODKA updates without touching larp.exe or vodka.exe." },
    { el: $("step3"), btn: $("btn-gomods"), help: "Pick which mods are on." },
    { el: $("step4"), btn: $("btn-restore"), help: "Removes mod DLLs or restores backed-up original launcher files." },
  ];
  steps.forEach((s, i) => {
    s.el.onmouseenter = () => { n.idx[0] = i; applyFocus(); };
    zones[0].push({ el: s.el, help: s.help, act: () => s.btn.click(), disabled: s.btn.disabled });
  });
}

function blockedHelp() {
  return S.launcher && !S.launcher.ok ? S.launcher.message : "";
}

const SETTINGS_ROWS = [
  { name: "Start the game with", help: "Which of your start files (or VODKA Launcher) the Play button uses." },
  { name: "Launcher folder", help: "The LARP or VODKA folder you play from. Mod choices are saved in mods.ini there." },
  { name: "Updates", help: "Check for newer mod packages and newer upstream LARP releases from github.com/larpcity/larp." },
  { name: "About", help: "What this program does and doesn't do." },
];

function renderSettings() {
  const n = nav.settings;
  zones = [[], []];
  const list = $("settings-list");
  list.replaceChildren();
  SETTINGS_ROWS.forEach((row, i) => {
    const r = el("div", "row" + (i === n.idx[0] ? " selected" : ""));
    r.append(el("span", "name", row.name));
    r.onclick = () => { n.zone = 0; n.idx[0] = i; n.idx[1] = 0; render(); };
    list.append(r);
    const enter = () => { if (zones[1].length) { n.zone = 1; n.idx[1] = 0; render(); } };
    zones[0].push({ el: r, help: row.help, act: enter, right: enter, select: () => { n.idx[0] = i; n.idx[1] = 0; render(); } });
  });

  const d = $("settings-detail");
  d.replaceChildren();
  const hero = el("div", "hero menu");
  hero.append(el("h1", null, SETTINGS_ROWS[n.idx[0]].name));
  d.append(hero);
  const addButton = (box, label, fn, help, disabled) => {
    const b = el("button", "btn", label);
    b.disabled = !!disabled;
    b.onclick = fn;
    box.append(b);
    zones[1].push({ el: b, act: fn, help, disabled });
  };

  if (n.idx[0] === 0) {
    if (!S.root) { d.append(el("div", "desc", "Pick your launcher folder first (Install tab).")); return; }
    if (!S.scripts.length) { d.append(el("div", "desc", "No start files (.cmd, .bat, or vodka-launcher.exe) were found in your launcher folder.")); return; }
    d.append(el("div", "section-title", "Start files found"));
    const box = el("div", "switches");
    S.scripts.forEach((name) => {
      const r = el("div", "row");
      r.append(el("span", "name", name));
      const used = name === S.start;
      r.append(el("span", "val" + (used ? " on" : ""), used ? "In use" : ""));
      const pick = async () => { S = await call("set_start", { name }); render(); };
      r.onclick = pick;
      box.append(r);
      zones[1].push({ el: r, act: pick, help: `Play runs ${name}.` });
    });
    d.append(box);
  } else if (n.idx[0] === 1) {
    const kv = el("div", "kv"); kv.append(el("b", null, "Folder"), el("code", null, S.root || "Not picked yet"));
    const kv2 = el("div", "kv"); kv2.append(el("b", null, "Mod choices file"), el("code", null, S.ini || "-"));
    const kv3 = el("div", "kv"); kv3.append(el("b", null, "Launcher program"), el("code", null, S.exe_name || "-"));
    d.append(kv, kv3, kv2);
    const box = el("div", "actions-row");
    addButton(box, "Open folder", () => call("open_folder"), "Opens the launcher folder in Explorer.", !S.root);
    addButton(box, S.root ? "Change" : "Browse", pickFolder, "Pick a different launcher folder.");
    d.append(box);
  } else if (n.idx[0] === 2) {
    const kv = el("div", "kv"); kv.append(el("b", null, "Mod list"), el("span", null, S.catalog_source === "online" ? "Online: newest release (fxceless/bbc-mods)" : "Built in (not checked online yet)"));
    const kv2 = el("div", "kv"); kv2.append(el("b", null, "Newest mod pack"), el("span", null, "v" + S.catalog.version + (S.catalog.universal ? " (Universal DLL)" : S.catalog.package ? "" : " (no download yet)")));
    const instText = !S.installed
      ? "No"
      : (S.installed === "outdated" || S.installed === "custom")
        ? `Outdated (${S.install_mode || "universal"}) → v${S.catalog.version} available`
        : `v${S.installed} (${S.install_mode || "legacy"})`;
    const kv3 = el("div", "kv"); kv3.append(el("b", null, "Installed mods"), el("span", null, instText));
    const isVodkaUpd = S.launcher && S.launcher.family === "VODKA";
    const kv4 = el("div", "kv");
    if (isVodkaUpd) {
      const vv = S.launcher.version ? `v${S.launcher.version} — ` : "";
      kv4.append(el("b", null, "VODKA launcher"), el("span", null, `${vv}update via VODKA Launcher (BBC mods stay intact)`));
    } else {
      kv4.append(el("b", null, "Upstream LARP"), el("span", null, S.larp_update ? (S.larp_update.available ? `v${S.larp_update.current} → v${S.larp_update.latest} available` : `v${S.larp_update.current} (up to date)`) : "Not checked yet"));
    }
    const kv5 = el("div", "kv"); kv5.append(el("b", null, "Manager version"), el("span", null, "v" + (S.manager_version || "0.1.0") + (S.manager_update_available && S.catalog.manager ? ` → v${S.catalog.manager.version} available` : " (up to date)")));
    d.append(kv, kv2, kv3, kv4, kv5);
    const box = el("div", "actions-row");
    addButton(
      box,
      S.auto_update_mods ? "Auto-update mods: On" : "Auto-update mods: Off",
      async () => { S = await call("set_auto_update_mods", { on: !S.auto_update_mods }); render(); },
      "When on, automatically downloads and installs newer mod packs from fxceless/bbc-mods on launch."
    );
    addButton(box, "Check for updates", checkUpdates, "Checks fxceless/bbc-mods and larpcity/larp for newer releases.");
    if (S.installed && !S.up_to_date && !S.running && (!S.launcher || S.launcher.ok)) {
      addButton(box, `Update Mods to v${S.catalog.version}`, install, "Downloads and installs the newest mod DLLs and packs into your launcher folder.");
    }
    if (S.manager_update_available && S.catalog.manager) {
      addButton(box, `Update Manager to v${S.catalog.manager.version}`, updateManager, "Downloads and replaces BBC Mod Manager, then restarts.");
    }
    addButton(box, "Mod releases", () => call("open_releases"), "Opens the BBC Mods release page in your browser.");
    addButton(box, "LARP releases", () => call("open_larp_releases"), "Opens github.com/larpcity/larp/releases in your browser.");
    addButton(box, "VODKA releases", () => call("open_vodka_releases"), "Opens github.com/skuza-oss/vodka/releases in your browser.");
    d.append(box);
  } else {
    d.append(el("div", "desc",
      "BBC Mod Manager puts the mods' launcher build in place, keeps a backup of what it replaces, and switches mods on and off. " +
      "Downloads come only from the mods' own GitHub release page, and every download is checked (sha256) before anything is changed. " +
      "It needs no administrator rights, changes nothing outside your launcher folder, and runs nothing in the background."));
    d.append(el("div", "desc", "Free software under the GPL-3.0 licence. Fonts: Anton and Barlow Condensed (SIL Open Font License)."));
  }
}

// ------------------------------------------------------------------ focus + help

function applyFocus() {
  document.querySelectorAll(".focus").forEach((e) => e.classList.remove("focus"));
  document.body.classList.toggle("zone-list", nav[tab].zone === 0);
  const n = nav[tab];
  let z = zones[n.zone] || [];
  if (!z.length && n.zone === 1) { n.zone = 0; z = zones[0]; }
  if (!z.length) { $("help").textContent = ""; renderHints(); return; }
  n.idx[n.zone] = Math.max(0, Math.min(n.idx[n.zone], z.length - 1));
  const item = z[n.idx[n.zone]];
  item.el.classList.add("focus");
  item.el.scrollIntoView({ block: "nearest" });
  $("help").textContent = item.help || "";
  renderHints();
}

function renderHints() {
  const h = $("hints");
  h.replaceChildren();
  const hint = (keys, text) => {
    const s = el("span");
    keys.forEach((k) => s.append(el("span", "key", k)));
    s.append(text);
    h.append(s);
  };
  const n = nav[tab];
  hint(["↑", "↓"], "Move");
  if (tab === "mods" && n.zone === 1) { hint(["←", "→"], "Change"); hint(["Esc"], "Back"); }
  else if (tab !== "install" && n.zone === 1) { hint(["Enter"], "Select"); hint(["Esc"], "Back"); }
  else hint(["Enter"], "Select");
  hint(["Q", "E"], "Tabs");
  hint(["P"], "Play");
}

function move(d) {
  const n = nav[tab];
  const z = zones[n.zone];
  if (!z.length) return;
  let i = n.idx[n.zone];
  for (let k = 0; k < z.length; k++) {
    i = (i + d + z.length) % z.length;
    if (!z[i].disabled || n.zone === 1 || tab !== "install") break;
  }
  n.idx[n.zone] = i;
  if (n.zone === 0 && z[i].select) z[i].select(); else applyFocus();
}

function current() {
  const n = nav[tab];
  return (zones[n.zone] || [])[n.idx[n.zone]];
}

function back() {
  const n = nav[tab];
  if (n.zone === 1) { n.zone = 0; render(); }
}

function setTab(t) {
  tab = t;
  render();
}

function key(k) {
  if (!$("modal").hidden) {
    if (k === "enter") confirmBox.open && confirmBox.open(true);
    if (k === "back") confirmBox.open && confirmBox.open(false);
    return;
  }
  const c = current();
  switch (k) {
    case "up": move(-1); break;
    case "down": move(1); break;
    case "left": if (c && c.left) c.left(); else back(); break;
    case "right": if (c && c.right) c.right(); break;
    case "enter": if (c && c.act && !c.disabled) c.act(); break;
    case "back": back(); break;
    case "prevtab": setTab(TABS[(TABS.indexOf(tab) + TABS.length - 1) % TABS.length]); break;
    case "nexttab": setTab(TABS[(TABS.indexOf(tab) + 1) % TABS.length]); break;
    case "play": play(); break;
  }
}

document.addEventListener("keydown", async (e) => {
  if (capturingPadAction) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      capturingPadAction = null;
      padCapFirstBtn = null;
      render();
    }
    return;
  }
  if (capturingKeyAction) {
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Escape") {
      capturingKeyAction = null;
      kbCapMod = null;
      render();
      return;
    }
    if (e.key === "Meta") {
      return;
    }
    const modName = domModName(e);
    if (modName) {
      if (capturingKeyAction === "kb_move_mod") {
        commitKeyBind(capturingKeyAction, modName);
        return;
      }
      if (!kbCapMod) {
        kbCapMod = modName;
        render();
      }
      return;
    }
    const visfKey = domCodeToVisfKey(e);
    if (!visfKey) {
      toast(`Unsupported key: ${e.code || e.key}`);
      return;
    }
    const act = capturingKeyAction;
    const mod = act === "kb_move_mod" ? null : activeEventMod(e);
    const val = mod && mod !== visfKey ? `${mod}+${visfKey}` : visfKey;
    commitKeyBind(act, val);
    return;
  }
  const map = {
    ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right",
    Enter: "enter", " ": "enter", Escape: "back", Backspace: "back",
    q: "prevtab", Q: "prevtab", e: "nexttab", E: "nexttab", p: "play", P: "play",
  };
  const k = map[e.key];
  if (k) { e.preventDefault(); key(k); }
});

document.addEventListener("keyup", (e) => {
  if (!capturingKeyAction || !kbCapMod) return;
  const modName = domModName(e);
  if (modName && modName === kbCapMod) {
    e.preventDefault();
    e.stopPropagation();
    commitKeyBind(capturingKeyAction, kbCapMod);
  }
});

document.addEventListener("mousedown", (e) => {
  if (!capturingKeyAction) return;
  const btnName = domMouseButtonToVisf(e.button);
  if (!btnName) return;
  const act = capturingKeyAction;
  const mod = act === "kb_move_mod" ? null : activeEventMod(e);
  // Let bare left-click interact with buttons (e.g. clicking the capturing button again to cancel);
  // capture LMB when paired with Alt/Ctrl/Shift, and capture RMB/MMB/Mouse4/Mouse5 anytime!
  if (btnName === "LMB" && !mod) return;
  e.preventDefault();
  e.stopPropagation();
  const val = mod ? `${mod}+${btnName}` : btnName;
  commitKeyBind(act, val);
}, true);

document.addEventListener("contextmenu", (e) => {
  if (capturingKeyAction || performance.now() < kbCapSuppressUntil) {
    e.preventDefault();
    e.stopPropagation();
  }
}, true);

document.addEventListener("auxclick", (e) => {
  if (capturingKeyAction || performance.now() < kbCapSuppressUntil) {
    e.preventDefault();
    e.stopPropagation();
  }
}, true);

document.addEventListener("click", (e) => {
  if (performance.now() < kbCapSuppressUntil) {
    e.preventDefault();
    e.stopPropagation();
  }
}, true);

document.addEventListener("wheel", (e) => {
  if (!capturingKeyAction) return;
  if (capturingKeyAction === "kb_move_mod") return;
  if (e.deltaY === 0) return;
  e.preventDefault();
  e.stopPropagation();
  const wName = e.deltaY < 0 ? "WheelUp" : "WheelDown";
  const mod = activeEventMod(e);
  const val = mod ? `${mod}+${wName}` : wName;
  commitKeyBind(capturingKeyAction, val);
}, { capture: true, passive: false });

// Controller: D-pad, A / B, LB / RB, Start.
// Only act when the manager window actually has OS focus so playing the game in the
// foreground with a controller never triggers background manager buttons (e.g. Open folder).
let winFocused = document.hasFocus();
window.addEventListener("focus", () => { winFocused = true; });
window.addEventListener("blur", () => { winFocused = false; });
listen("window-focus", (e) => { winFocused = !!e.payload; });

const padPrev = {};
async function commitPadBind(act, val) {
  capturingPadAction = null;
  padCapFirstBtn = null;
  try {
    S = await call("set_visf_padbind", { action: act, value: val });
    toast(`Controller bound ${act.replace(/^pad_/, "")} → ${val}`, true);
  } catch { /* toast shown */ }
  render();
}

function pollPad() {
  const pads = navigator.getGamepads ? navigator.getGamepads() : [];
  const active = winFocused && document.hasFocus() && !document.hidden;

  if (capturingPadAction) {
    if (active) {
      const nowDown = snapshotPadButtons();
      for (const ign of [...padCapIgnore]) {
        if (!nowDown.has(ign)) padCapIgnore.delete(ign);
      }
      const fresh = [...nowDown].filter((i) => !padCapPrevDown.has(i) && !padCapIgnore.has(i));
      const released = [...padCapPrevDown].filter((i) => !nowDown.has(i) && !padCapIgnore.has(i));
      padCapPrevDown = nowDown;

      const act = capturingPadAction;
      if (fresh.length > 0) {
        const names = fresh.map((i) => PAD_BTN_NAMES[i]).filter(Boolean);
        if (padCapFirstBtn) {
          const second = names.find((n) => n !== padCapFirstBtn);
          if (second) commitPadBind(act, `${padCapFirstBtn}+${second}`);
        } else if (act === "pad_move_mod") {
          if (names[0]) commitPadBind(act, names[0]);
        } else if (names.length >= 2) {
          const first = names.find((n) => PAD_MOD_PREF.has(n)) || names[0];
          const second = names.find((n) => n !== first);
          if (second) commitPadBind(act, `${first}+${second}`);
        } else if (names[0]) {
          padCapFirstBtn = names[0];
          render();
        }
      } else if (padCapFirstBtn && released.some((i) => PAD_BTN_NAMES[i] === padCapFirstBtn)) {
        commitPadBind(act, padCapFirstBtn);
      }
    }
    // Keep padPrev synced so releasing captured buttons never triggers menu navigation next frame.
    for (const p of pads) {
      if (!p) continue;
      for (const b of [0, 1, 4, 5, 9, 12, 13, 14, 15]) {
        padPrev[p.index + ":" + b] = !!(p.buttons[b] && p.buttons[b].pressed);
      }
    }
    requestAnimationFrame(pollPad);
    return;
  }

  for (const p of pads) {
    if (!p) continue;
    const map = { 12: "up", 13: "down", 14: "left", 15: "right", 0: "enter", 1: "back", 4: "prevtab", 5: "nexttab", 9: "play" };
    for (const [b, k] of Object.entries(map)) {
      const down = !!(p.buttons[b] && p.buttons[b].pressed);
      const id = p.index + ":" + b;
      if (active && down && !padPrev[id]) key(k);
      padPrev[id] = down;
    }
    const ay = p.axes[1] || 0, ax = p.axes[0] || 0;
    const stick = ay < -0.6 ? "up" : ay > 0.6 ? "down" : ax < -0.6 ? "left" : ax > 0.6 ? "right" : null;
    const sid = p.index + ":stick";
    if (active && stick && padPrev[sid] !== stick) key(stick);
    padPrev[sid] = stick;
  }
  requestAnimationFrame(pollPad);
}
requestAnimationFrame(pollPad);

// ------------------------------------------------------------------ actions

function setBusy(b) {
  busy = b;
  render();
}

function progress(show, stage, done, total) {
  $("progress").hidden = !show;
  const bar = $("bar");
  if (!show) return;
  const pct = total ? Math.round((done / total) * 100) : 0;
  bar.classList.toggle("indeterminate", !total);
  bar.style.width = pct + "%";
  const mb = (x) => (x / 1048576).toFixed(1);
  $("progress-text").textContent = total && stage.startsWith("Downloading")
    ? `${stage}  ${mb(done)} / ${mb(total)} MB` : total ? `${stage}  ${pct}%` : stage + "…";
}

listen("progress", (e) => progress(true, e.payload.stage, e.payload.done, e.payload.total));

async function pickFolder() {
  try { S = await call("pick_folder"); } catch { return; }
  render();
  if (S.root) toast("Launcher folder set.", true);
}

async function selectLauncher(path) {
  if (busy) return;
  try { S = await call("select_launcher", { path }); } catch { return; }
  render();
  const fam = S.launcher && S.launcher.family ? S.launcher.family : "Launcher";
  toast(`Switched to ${fam}.`, true);
}

async function pickGameDir() {
  if (busy || (S && S.running)) return;
  try { S = await call("pick_game_dir"); } catch { return; }
  render();
  if (S.mandy_patch && S.mandy_patch.game_dir) toast("the Xbox title game folder set.", true);
}

async function applyMandyPatch() {
  if (busy || !S) return;
  if (S.running) { toast("Close the Xbox title first before patching the texture file."); return; }
  const ok = await confirmBox(
    "Apply Mandy Skin/Areola Patch?",
    "Backs up data\\ttdb\\peds\\ttdb_peds_1_3.ttpf to ttdb_peds_1_3.ttpf.bbc-orig and patches ONLY Mandy's chest diffuse (#988) with tone-matched rosy-tan areolas (takes ~2 seconds). Lucia, Vicki, and all other textures stay untouched.",
    "Apply Patch"
  );
  if (!ok) return;
  setBusy(true);
  progress(true, "Preparing Mandy areola patch", 0, 0);
  try {
    S = await call("apply_mandy_patch");
    if (S.mandy_patch && S.mandy_patch.state === "patched") {
      banner("Mandy Areola Patch Applied", "Original backed up as ttdb_peds_1_3.ttpf.bbc-orig.");
    } else {
      toast("Patch cancelled — no the Xbox title folder selected.", true);
    }
  } catch {
    banner("Mandy Patch Failed", "See the message on the right.", true);
  } finally {
    progress(false);
    setBusy(false);
  }
}

async function restoreMandyPatch() {
  if (busy || !S) return;
  if (S.running) { toast("Close the Xbox title first before restoring the texture file."); return; }
  const ok = await confirmBox(
    "Restore Original Texture?",
    "Restores the untouched stock ttdb_peds_1_3.ttpf from ttdb_peds_1_3.ttpf.bbc-orig.",
    "Restore"
  );
  if (!ok) return;
  setBusy(true);
  progress(true, "Restoring original texture", 0, 0);
  try {
    S = await call("restore_mandy_patch");
    banner("Original Texture Restored", "Mandy's texture is back to stock.");
  } catch {
    banner("Restore Failed", "See the message on the right.", true);
  } finally {
    progress(false);
    setBusy(false);
  }
}

async function applyPesterPatch(skipConfirm) {
  if (busy || !S) return false;
  if (S.running) { toast("Close the Xbox title first before patching the UI archive."); return false; }
  if (skipConfirm !== true) {
    const ok = await confirmBox(
      "Apply Pester & Fappages UI Art Patch?",
      "Backs up data\\ttdb\\ui\\ttdb_ui.ttpf to ttdb_ui.ttpf.bbc-orig and patches ONLY 22 unused slots with 20 AI Pester portraits plus custom Pester (flame) and Fappages (\"FP\") phone app icons (takes ~0.4 seconds). All stock UI and HUD textures stay untouched.",
      "Apply Patch"
    );
    if (!ok) return false;
  }
  setBusy(true);
  progress(true, "Applying Pester & Fappages UI art patch", 0, 0);
  try {
    S = await call("apply_pester_patch");
    if (S.pester_patch && S.pester_patch.state === "patched") {
      banner("Pester & Fappages UI Patch Applied", "Original backed up as ttdb_ui.ttpf.bbc-orig.");
      return true;
    } else {
      toast("Patch cancelled — no the Xbox title folder selected.", true);
      return false;
    }
  } catch {
    banner("Pester UI Patch Failed", "See the message on the right.", true);
    return false;
  } finally {
    progress(false);
    setBusy(false);
  }
}

async function restorePesterPatch() {
  if (busy || !S) return;
  if (S.running) { toast("Close the Xbox title first before restoring the UI archive."); return; }
  const ok = await confirmBox(
    "Restore Original UI Archive?",
    "Restores the untouched stock ttdb_ui.ttpf from ttdb_ui.ttpf.bbc-orig.",
    "Restore"
  );
  if (!ok) return;
  setBusy(true);
  progress(true, "Restoring original UI archive", 0, 0);
  try {
    S = await call("restore_pester_patch");
    banner("Original UI Archive Restored", "ttdb_ui.ttpf is back to stock.");
  } catch {
    banner("Restore Failed", "See the message on the right.", true);
  } finally {
    progress(false);
    setBusy(false);
  }
}

async function updateLarp() {
  if (busy || !S || !S.larp_update) return;
  if (!S.larp_update.available && !S.legacy_compiled_exe) return;
  const title = S.legacy_compiled_exe
    ? `Install stock LARP v${S.larp_update.latest}?`
    : `Update LARP to v${S.larp_update.latest}?`;
  const ok = await confirmBox(
    title,
    `Downloads official stock LARP v${S.larp_update.latest} from github.com/larpcity/larp and updates your folder in place. Your Universal mods, mods.ini, custom radios, saves and shader cache stay untouched.`,
    S.legacy_compiled_exe ? "Install Stock LARP" : "Update LARP"
  );
  if (!ok) return;
  setBusy(true);
  progress(true, "Checking larpcity/larp releases", 0, 0);
  try {
    S = await call("update_larp");
    banner(`Stock LARP v${S.larp_update ? S.larp_update.current : ""} ready`, "Your mods, custom radios and saves were kept.");
  } catch {
    banner("LARP update failed", "See the message on the right.", true);
  } finally {
    progress(false);
    setBusy(false);
  }
}

async function installStockLarp() {
  if (busy) return;
  if (!S || !S.larp_update) {
    try { S = await call("check_larp_update"); render(); } catch { setTab("install"); return; }
  }
  await updateLarp();
}

async function install() {
  if (busy) return;
  setBusy(true);
  progress(true, "Starting", 0, 0);
  try {
    S = await call("install_online");
    banner("Mod support installed", "Pick your mods, then hit Play.");
  } catch {
    banner("Install failed", "Nothing was changed. See the message on the right.", true);
  } finally {
    progress(false);
    setBusy(false);
  }
}

async function installZip() {
  if (busy) return;
  setBusy(true);
  try {
    let r = await call("install_file", { path: null, force: false });
    if (r.unknown) {
      setBusy(false);
      const ok = await confirmBox("Unknown package",
        "This zip isn't the one the newest release lists, so it can't be checked. Only install it if you trust where it came from. Install anyway?",
        "Install anyway");
      if (!ok) return;
      setBusy(true);
      r = await call("install_file", { path: r.path, force: true });
    }
    if (r.status) { S = r.status; banner("Mod support installed", "Pick your mods, then hit Play."); }
  } catch {
    banner("Install failed", "See the message on the right.", true);
  } finally {
    progress(false);
    setBusy(false);
  }
}

async function restore() {
  if (busy) return;
  const ok = await confirmBox("Restore the original?",
    "This puts back the launcher files that were there before mod support was installed. Your mod choices stay saved in mods.ini.",
    "Restore");
  if (!ok) return;
  setBusy(true);
  try {
    S = await call("restore");
    banner("Original restored", "Mod support is off. Install it again any time.");
  } catch { /* toast shown */ } finally { setBusy(false); }
}

async function play() {
  if (!S || $("btn-play").disabled) return;
  if (needsPesterPatch()) {
    const applyNow = await confirmBox(
      "Pester & Fappages UI Art Patch Not Applied",
      "VISF is enabled, but the Pester & Fappages UI Art Patch isn't applied yet (Pester will show stock placeholder cards and icons).\n\nClick Apply Now to patch in ~0.4 seconds before playing, or Launch Anyway.",
      "Apply Now",
      "Launch Anyway"
    );
    if (applyNow) {
      const ok = await applyPesterPatch(true);
      if (!ok) return;
    }
  }
  try {
    const isVodkaGui = S.launcher && S.launcher.family === "VODKA" && S.start && S.start.toLowerCase() === "vodka-launcher.exe";
    S = await call("play");
    banner(
      "Starting",
      isVodkaGui
        ? "VODKA Launcher opened — click Play inside VODKA Launcher with your BBC mods active."
        : "The game opens in its own window."
    );
  } catch { /* toast shown */ }
  render();
}

async function updateManager() {
  if (busy) return;
  setBusy(true);
  progress(true, "Checking manager release", 0, 0);
  try {
    await call("update_manager");
  } catch {
    banner("Manager update failed", "See the message on the right.", true);
    progress(false);
    setBusy(false);
  }
}

async function autoUpdateModsIfReady() {
  if (busy || !S || !S.auto_update_mods || !S.root || !S.installed || S.up_to_date || S.running) return;
  if (S.catalog_source !== "online") return;
  if (S.launcher && !S.launcher.ok) return;
  setBusy(true);
  progress(true, `Auto-updating mods to v${S.catalog.version}`, 0, 0);
  try {
    S = await call("install_online");
    banner(`Mods auto-updated to v${S.catalog.version}`, "Latest mods from fxceless/bbc-mods are ready.");
  } catch {
    toast("Auto-update failed — click Update Mods to retry.");
  } finally {
    progress(false);
    setBusy(false);
  }
}

async function checkUpdates() {
  try {
    S = await call("refresh_catalog");
    if (S.installed && !S.up_to_date && S.auto_update_mods && !S.running && (!S.launcher || S.launcher.ok)) {
      await autoUpdateModsIfReady();
    } else if (S.installed && !S.up_to_date) {
      toast(`v${S.catalog.version} is out — click Update Mods to install the latest DLLs.`, true);
    } else {
      toast("Mods are up to date.", true);
    }
  } catch { /* toast shown */ }
  render();
}

$("btn-pick").onclick = pickFolder;
$("btn-update-larp").onclick = updateLarp;
$("btn-getlarp").onclick = () => call("open_larp_releases");
$("btn-getlarp2").onclick = () => call("open_larp_releases");
$("btn-getvodka").onclick = () => call("open_vodka_releases");
$("btn-install").onclick = install;
$("btn-zip").onclick = installZip;
$("btn-restore").onclick = restore;
$("btn-gomods").onclick = () => setTab("mods");
$("btn-play").onclick = play;
$("win-min").onclick = () => appWindow.minimize();
$("win-close").onclick = () => appWindow.close();
document.querySelectorAll(".tabs button").forEach((b) => (b.onclick = () => setTab(b.dataset.tab)));
document.addEventListener("contextmenu", (e) => e.preventDefault());

// ------------------------------------------------------------------ the skyline

(function skyline() {
  const svg = $("skyline");
  let seed = 7;
  const rnd = () => ((seed = (seed * 16807) % 2147483647) / 2147483647);
  let x = 0, d = "M0 300";
  while (x < 1600) {
    const w = 26 + rnd() * 60;
    const h = 40 + rnd() * (x > 520 && x < 900 ? 230 : 120);
    d += ` L${x.toFixed(0)} ${300 - h} L${(x + w).toFixed(0)} ${300 - h}`;
    if (rnd() > 0.82) d += ` L${(x + w / 2).toFixed(0)} ${300 - h - 30} L${(x + w / 2 + 2).toFixed(0)} ${300 - h}`;
    x += w;
  }
  d += " L1600 300 Z";
  const p = document.createElementNS("http://www.w3.org/2000/svg", "path");
  p.setAttribute("d", d);
  p.setAttribute("fill", "#1a0830");
  svg.append(p);
})();

// ------------------------------------------------------------------ start

(async () => {
  await refresh();
  if (S && !S.root) setTab("install");
  invoke("refresh_catalog").then(async (s) => {
    S = s;
    render();
    await autoUpdateModsIfReady();
  }).catch(() => {});
  setInterval(async () => {
    if (busy || !$("modal").hidden) return;
    try {
      const s = await invoke("get_status");
      const changed = !S
        || s.running !== S.running
        || s.installed !== S.installed
        || s.install_mode !== S.install_mode
        || s.legacy_compiled_exe !== S.legacy_compiled_exe
        || (s.larp_update && s.larp_update.latest) !== (S.larp_update && S.larp_update.latest)
        || (s.mandy_patch && s.mandy_patch.state) !== (S.mandy_patch && S.mandy_patch.state)
        || (s.mandy_patch && s.mandy_patch.backup) !== (S.mandy_patch && S.mandy_patch.backup)
        || (s.mandy_patch && s.mandy_patch.game_dir) !== (S.mandy_patch && S.mandy_patch.game_dir)
        || (s.pester_patch && s.pester_patch.state) !== (S.pester_patch && S.pester_patch.state)
        || (s.pester_patch && s.pester_patch.backup) !== (S.pester_patch && S.pester_patch.backup)
        || (s.pester_patch && s.pester_patch.game_dir) !== (S.pester_patch && S.pester_patch.game_dir)
        || JSON.stringify(s.switches) !== JSON.stringify(S.switches)
        || JSON.stringify(s.visf_keybinds) !== JSON.stringify(S.visf_keybinds);
      S = s;
      if (changed && !capturingKeyAction && !capturingPadAction) render(); else renderPlay();
    } catch { /* ignore */ }
  }, 3000);
})();
