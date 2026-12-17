//! the Xbox title Salon Plus (`salon_plus.dll`, standalone universal BBC Mods C-ABI SDK plugin).
//!
//! 1. **Retain Salon Hairstyles & Makeup**: saves your salon/Body Studio hairstyle, hair color,
//!    facial hair, and makeup per character (`salon-plus.ini`) and automatically restores them
//!    after sleeping, showering, freshening up, or using "Get Dressed" via the Xbox title's native atomic
//!    clothing composer (`RVA_REQ_REMOVE` + `RVA_REQ_ADD` + `RVA_REQ_SUBMIT`).
//! 2. **All Styles at Every Salon**: dynamically merges all hairstyles, hair colors, makeup, and
//!    facial hair styles across same-gender salons inside the Xbox title's live `CatalogTree`
//!    (`[base + 0x0ABB_8E50]`) so any salon / barbershop / makeup place offers the full selection.

mod clothing;
mod detour;
mod persist;
mod rva;
mod salon_catalog;
mod sdk;

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use rva::{
    BASE, ENTRY_UNLOCK, RVA_NATIVES_LOCK, RVA_UNLOCK, TLS_INDEX, base, init_log, log, now_ms,
    player_ped,
};

static ORIG_UNLOCK: AtomicUsize = AtomicUsize::new(0);
static LAST_TICK_MS: AtomicU64 = AtomicU64::new(0);
static LAST_CATALOG_SYNC_MS: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static IN_TICK: Cell<bool> = const { Cell::new(false) };
}

extern "C" fn get_retain() -> bool {
    persist::is_retain_enabled()
}

extern "C" fn set_retain(on: bool) {
    persist::set_retain_enabled(on);
    log(&format!(
        "setting: Retain Salon Hair & Makeup = {}",
        if on { "On" } else { "Off" }
    ));
}

extern "C" fn get_all_salons() -> bool {
    salon_catalog::is_all_salons_enabled()
}

extern "C" fn set_all_salons(on: bool) {
    salon_catalog::set_all_salons_enabled(on);
    persist::save_ini();
    log(&format!(
        "setting: All Styles at Every Salon = {}",
        if on { "On" } else { "Off" }
    ));
}

fn tick_script_thread_locked() {
    let now = now_ms();
    if now.saturating_sub(LAST_TICK_MS.load(Ordering::Relaxed)) < 150 {
        return;
    }
    LAST_TICK_MS.store(now, Ordering::Relaxed);

    if now.saturating_sub(LAST_CATALOG_SYNC_MS.load(Ordering::Relaxed)) >= 3000 {
        LAST_CATALOG_SYNC_MS.store(now, Ordering::Release);
        salon_catalog::sync_catalog_tree();
    }

    if let Some(ped) = player_ped() {
        persist::tick_locked(ped);
    }
}

unsafe extern "win64" fn hook_unlock(lock_ptr: usize) {
    let b = base();
    if b != 0 && lock_ptr == b + RVA_NATIVES_LOCK && !IN_TICK.with(|c| c.get()) {
        IN_TICK.with(|c| c.set(true));
        tick_script_thread_locked();
        IN_TICK.with(|c| c.set(false));
    }

    let orig = ORIG_UNLOCK.load(Ordering::Acquire);
    if orig != 0 {
        let f: unsafe extern "win64" fn(usize) = unsafe { std::mem::transmute(orig) };
        unsafe { f(lock_ptr) };
    }
}

/// BBC Mods universal plugin entry point (compatible with both VODKA and LARP).
#[unsafe(no_mangle)]
pub extern "C" fn bbc_mod_init(game_base: usize, tls_index: u32) -> i32 {
    BASE.store(game_base, Ordering::Release);
    TLS_INDEX.store(tls_index, Ordering::Release);
    init_log();
    log(&format!(
        "salon_plus v0.1.0 initializing (base={game_base:#x}, tls={tls_index})"
    ));

    persist::load_ini();

    if sdk::init() {
        sdk::register_switch(
            "Salon Plus",
            "salon_plus.retain",
            "Retain Salon Hair & Makeup",
            "Automatically retain and reapply your salon hairstyle, hair color, facial hair, and makeup after sleeping, showering, freshening up, or getting dressed.",
            get_retain,
            set_retain,
        );
        sdk::register_switch(
            "Salon Plus",
            "salon_plus.all_salons",
            "All Styles at Every Salon",
            "Unlock all hairstyles, hair colors, makeup, and facial hair styles offered across Leonida at every salon, hair salon, and barbershop.",
            get_all_salons,
            set_all_salons,
        );
        sdk::bbc_log("salon_plus: initialized standalone Salon Plus plugin");
        log("sdk: registered Pause Menu > Mod Settings switches");
    } else {
        log("sdk: bbc_mods.dll C-ABI not found (running standalone without Pause Menu switches)");
    }

    salon_catalog::install_hooks(game_base);
    persist::install_hooks(game_base);

    match unsafe {
        detour::detour_or_chain(
            game_base + RVA_UNLOCK,
            ENTRY_UNLOCK,
            &[],
            hook_unlock as *const () as usize,
            &ORIG_UNLOCK,
        )
    } {
        Ok(mode) => {
            log(&format!("hook OK: Unlock(RVA_NATIVES_LOCK) (+{RVA_UNLOCK:#x}) [{mode}]"));
            0
        }
        Err(e) => {
            log(&format!("hook FAILED: Unlock(RVA_NATIVES_LOCK) (+{RVA_UNLOCK:#x}): {e}"));
            -1
        }
    }
}
