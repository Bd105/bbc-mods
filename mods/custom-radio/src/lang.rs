//! The mod's own texts in the game's language. Every text is here: one table per language.
//!
//! **Adding a language:** copy the `EN` table, translate its lines (same order as [`Text`]), and add it to
//! [`LANGUAGES`] with the game's code for that language (listed there). A language without its table shows
//! English.
//!
//! The game's language is the joaat of its code (`joaat("en")` = `0x08659ED8` by default, `joaat("fr")` =
//! `0xAA176149` read live with the game in French), as `LOCALIZATION::GET_CURRENT_LANGUAGE` returns it.

use std::sync::atomic::{AtomicU8, AtomicU32, AtomicUsize, Ordering};

use crate::sdk::read;

/// The mod's texts. A new text: add it here and one line for it in every table (same place).
#[derive(Clone, Copy)]
pub enum Text {
    // Native help texts (`feed.rs`).
    HeadphonesOn,
    HeadphonesOff,
    /// Followed by the volume, e.g. "Volume: " + "70%".
    VolumePrefix,
    /// The phone player's volume prompt: "Volume (70%)".
    Volume,
    // The phone (`phone_app.rs`, `icons.rs`): the app's name under its home screen tile, the player's prompts.
    AppName,
    HintPlayPause,
    HintTrack,
    HintStation,
    HintExit,
    NoStation,
    // The Radio Wheel's controls line (`wheel.rs`).
    Paused,
    Play,
    Pause,
    SkipPad,
    SkipKeyboard,
}

const COUNT: usize = Text::SkipKeyboard as usize + 1;

const EN: [&str; COUNT] = [
    "Headphones on\nRB + Left / Right: track\nRB + Down: pause\nRB + R3: volume",
    "Headphones off: radio paused.",
    "Volume: ",
    "Volume",
    "Music",
    "Play / Pause",
    "Track",
    "Station",
    "Exit",
    "No station",
    "Paused",
    "Play",
    "Pause",
    "LT/RT Skip",
    "PgUp/Dn Skip",
];

const FR: [&str; COUNT] = [
    "Écouteurs activés\nRB + gauche / droite : morceau\nRB + bas : pause\nRB + R3 : volume",
    "Écouteurs retirés : radio en pause.",
    "Volume : ",
    "Volume",
    "Musique",
    "Lecture / Pause",
    "Morceau",
    "Station",
    "Quitter",
    "Aucune station",
    "En pause",
    "Lecture",
    "Pause",
    "LT/RT Morceau",
    "PgUp/Dn Morceau",
];

/// `de`.
const DE: [&str; COUNT] = [
    "Kopfhörer an\nRB + Links / Rechts: Titel\nRB + Unten: Pause\nRB + R3: Lautstärke",
    "Kopfhörer ab: Radio pausiert.",
    "Lautstärke: ",
    "Lautstärke",
    "Musik",
    "Wiedergabe / Pause",
    "Titel",
    "Sender",
    "Beenden",
    "Kein Sender",
    "Pausiert",
    "Wiedergabe",
    "Pause",
    "LT/RT Titel",
    "PgUp/Dn Titel",
];

/// `it`.
const IT: [&str; COUNT] = [
    "Cuffie attivate\nRB + Sinistra / Destra: brano\nRB + Giù: pausa\nRB + R3: volume",
    "Cuffie disattivate: radio in pausa.",
    "Volume: ",
    "Volume",
    "Musica",
    "Riproduci / Pausa",
    "Brano",
    "Stazione",
    "Esci",
    "Nessuna stazione",
    "In pausa",
    "Riproduci",
    "Pausa",
    "LT/RT Brano",
    "PgUp/Dn Brano",
];

/// `es`.
const ES: [&str; COUNT] = [
    "Auriculares puestos\nRB + Izquierda / Derecha: canción\nRB + Abajo: pausa\nRB + R3: volumen",
    "Auriculares quitados: radio en pausa.",
    "Volumen: ",
    "Volumen",
    "Música",
    "Reproducir / Pausa",
    "Canción",
    "Emisora",
    "Salir",
    "Ninguna emisora",
    "En pausa",
    "Reproducir",
    "Pausa",
    "LT/RT Canción",
    "PgUp/Dn Canción",
];

/// `es-mx`.
const ES_MX: [&str; COUNT] = [
    "Audífonos puestos\nRB + Izquierda / Derecha: canción\nRB + Abajo: pausa\nRB + R3: volumen",
    "Audífonos quitados: radio en pausa.",
    "Volumen: ",
    "Volumen",
    "Música",
    "Reproducir / Pausa",
    "Canción",
    "Estación",
    "Salir",
    "Ninguna estación",
    "En pausa",
    "Reproducir",
    "Pausa",
    "LT/RT Canción",
    "PgUp/Dn Canción",
];

/// `pt` (Brazil).
const PT_BR: [&str; COUNT] = [
    "Fones de ouvido ligados\nRB + Esquerda / Direita: faixa\nRB + Baixo: pausa\nRB + R3: volume",
    "Fones de ouvido desligados: rádio pausado.",
    "Volume: ",
    "Volume",
    "Música",
    "Reproduzir / Pausar",
    "Faixa",
    "Estação",
    "Sair",
    "Nenhuma estação",
    "Pausado",
    "Reproduzir",
    "Pausar",
    "LT/RT Faixa",
    "PgUp/Dn Faixa",
];

/// `ru`.
const RU: [&str; COUNT] = [
    "Наушники включены\nRB + влево / вправо: трек\nRB + вниз: пауза\nRB + R3: громкость",
    "Наушники выключены: радио на паузе.",
    "Громкость: ",
    "Громкость",
    "Музыка",
    "Воспроизведение / Пауза",
    "Трек",
    "Станция",
    "Выход",
    "Нет станции",
    "Пауза",
    "Воспроизвести",
    "Пауза",
    "LT/RT Трек",
    "PgUp/Dn Трек",
];

/// `pl`.
const PL: [&str; COUNT] = [
    "Słuchawki włączone\nRB + lewo / prawo: utwór\nRB + dół: pauza\nRB + R3: głośność",
    "Słuchawki wyłączone: radio wstrzymane.",
    "Głośność: ",
    "Głośność",
    "Muzyka",
    "Odtwórz / Pauza",
    "Utwór",
    "Stacja",
    "Wyjdź",
    "Brak stacji",
    "Wstrzymano",
    "Odtwórz",
    "Pauza",
    "LT/RT Utwór",
    "PgUp/Dn Utwór",
];

/// `ko`.
const KO: [&str; COUNT] = [
    "헤드폰 켜짐\nRB + 왼쪽 / 오른쪽: 트랙\nRB + 아래: 일시정지\nRB + R3: 볼륨",
    "헤드폰 꺼짐: 라디오 일시정지.",
    "볼륨: ",
    "볼륨",
    "음악",
    "재생 / 일시정지",
    "트랙",
    "방송국",
    "나가기",
    "방송국 없음",
    "일시정지됨",
    "재생",
    "일시정지",
    "LT/RT 트랙",
    "PgUp/Dn 트랙",
];

/// `zh-hans`.
const ZH_CN: [&str; COUNT] = [
    "耳机已开启\nRB + 左 / 右：切换曲目\nRB + 下：暂停\nRB + R3：音量",
    "耳机已关闭：电台已暂停。",
    "音量：",
    "音量",
    "音乐",
    "播放 / 暂停",
    "曲目",
    "电台",
    "退出",
    "无电台",
    "已暂停",
    "播放",
    "暂停",
    "LT/RT 曲目",
    "PgUp/Dn 曲目",
];

/// `zh-hant`.
const ZH_TW: [&str; COUNT] = [
    "耳機已開啟\nRB + 左 / 右：切換曲目\nRB + 下：暫停\nRB + R3：音量",
    "耳機已關閉：電台已暫停。",
    "音量：",
    "音量",
    "音樂",
    "播放 / 暫停",
    "曲目",
    "電台",
    "離開",
    "無電台",
    "已暫停",
    "播放",
    "暫停",
    "LT/RT 曲目",
    "PgUp/Dn 曲目",
];

/// `(game language code, texts)`. The first one is the fallback. The 12 languages of the game's settings, their
/// codes read live on 1.0.2.1: `en`, `fr`, `de`, `it`, `es`, `es-mx`, `pt` (Brazil), `ru`, `pl`, `ko`, `zh-hans`
/// (Simplified), `zh-hant` (Traditional).
const LANGUAGES: &[(&str, &[&str; COUNT])] = &[
    ("en", &EN),
    ("fr", &FR),
    ("de", &DE),
    ("it", &IT),
    ("es", &ES),
    ("es-mx", &ES_MX),
    ("pt", &PT_BR),
    ("ru", &RU),
    ("pl", &PL),
    ("ko", &KO),
    ("zh-hans", &ZH_CN),
    ("zh-hant", &ZH_TW),
];

/// The text in the game's language (read now).
pub fn t(text: Text) -> &'static str {
    refresh();
    LANGUAGES[CURRENT.load(Ordering::Acquire)].1[text as usize]
}

const fn joaat(s: &[u8]) -> u32 {
    let mut h: u32 = 0;
    let mut i = 0;
    while i < s.len() {
        h = h.wrapping_add(s[i] as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// `GetCurrentLanguage` (`0x14195FAC0`) returns the language set in the game's settings (`0x142217510`: the u32 at
/// `0x1471B8C70`), else the one it took from Windows (`0x142217520`, cached at `0x1471B8C74`), else `en`. The two
/// are read straight from memory (no call, any thread), each time a text is made: a language changed in the
/// game's settings shows in the very next text (the phone's prompts as it opens).
const RVA_LANG_SET_READ: usize = 0x0221_7510;
/// `mov eax, [rip + 0x04FA175A]` / `mov [rcx], eax` / `ret`.
const ENTRY_LANG_SET_READ: &[u8] = &[0x8B, 0x05, 0x5A, 0x17, 0xFA, 0x04, 0x89, 0x01, 0xC3];
const RVA_LANG_SET: usize = 0x071B_8C70;
const RVA_LANG_SYSTEM_CMP: usize = 0x0221_7538;
/// `cmp eax, [rip + 0x04FA1736]` / `je` / `mov [rip + 0x04FA172E], eax`.
const ENTRY_LANG_SYSTEM_CMP: &[u8] = &[0x3B, 0x05, 0x36, 0x17, 0xFA, 0x04, 0x74, 0x06, 0x89, 0x05, 0x2E, 0x17, 0xFA, 0x04];
const RVA_LANG_SYSTEM: usize = 0x071B_8C74;
/// `joaat("en")`: the game's default.
const LANG_EN: u32 = 0x0865_9ED8;

static BASE: AtomicUsize = AtomicUsize::new(0);
/// 0 = code not checked yet, 1 = the title's code, 2 = not the expected code (texts stay in English).
static STATE: AtomicU8 = AtomicU8::new(0);
static LANGUAGE: AtomicU32 = AtomicU32::new(0);
/// Index in [`LANGUAGES`] (0 = English).
static CURRENT: AtomicUsize = AtomicUsize::new(0);

pub fn install(base: usize) {
    BASE.store(base, Ordering::Release);
}

/// The game's language hash (0 = not known yet).
pub fn language_hash() -> u32 {
    LANGUAGE.load(Ordering::Acquire)
}

/// Reads the game's language now (two memory reads) and selects its table.
fn refresh() {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || STATE.load(Ordering::Acquire) == 2 {
        return;
    }
    if STATE.load(Ordering::Acquire) == 0 {
        let same = |rva: usize, entry: &[u8]| entry.iter().enumerate().all(|(i, &b)| read::<u8>(base + rva + i) == Some(b));
        if !(same(RVA_LANG_SET_READ, ENTRY_LANG_SET_READ) && same(RVA_LANG_SYSTEM_CMP, ENTRY_LANG_SYSTEM_CMP)) {
            tracing::warn!("custom-radio: the game's language is not where 1.0.2.1 keeps it; texts stay in English");
            STATE.store(2, Ordering::Release);
            return;
        }
        STATE.store(1, Ordering::Release);
    }
    let set = read::<u32>(base + RVA_LANG_SET).unwrap_or(0);
    let lang = if set != 0 { set } else { read::<u32>(base + RVA_LANG_SYSTEM).filter(|&h| h != 0).unwrap_or(LANG_EN) };
    if LANGUAGE.swap(lang, Ordering::AcqRel) == lang {
        return;
    }
    let idx = LANGUAGES.iter().position(|(code, _)| joaat(code.as_bytes()) == lang);
    CURRENT.store(idx.unwrap_or(0), Ordering::Release);
    tracing::info!("custom-radio: game language = {lang:#010x}, mod texts in {}", LANGUAGES[idx.unwrap_or(0)].0);
}

/// The game's language hash, read now (to tell when texts already shown are in another one).
pub fn current() -> u32 {
    refresh();
    LANGUAGE.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_codes_match_the_game_hashes() {
        assert_eq!(joaat(b"en"), 0x0865_9ED8);
        assert_eq!(joaat(b"fr"), 0xAA17_6149);
        // Read in the game's log with larp's Chinese (Simplified / Traditional).
        assert_eq!(joaat(b"zh-hans"), 0xB451_36C5);
        assert_eq!(joaat(b"zh-hant"), 0x1A5A_82DA);
    }

    #[test]
    fn language_codes_are_distinct() {
        for (i, (a, _)) in LANGUAGES.iter().enumerate() {
            assert!(LANGUAGES[i + 1..].iter().all(|(b, _)| joaat(a.as_bytes()) != joaat(b.as_bytes())), "{a}");
        }
    }

    #[test]
    fn every_table_is_filled() {
        for (code, texts) in LANGUAGES {
            assert!(texts.iter().all(|s| !s.is_empty()), "{code}");
        }
    }
}
