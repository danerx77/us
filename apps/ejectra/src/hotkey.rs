//! Globalny gorący klawisz (domyślnie `Ctrl+Alt+E`): pokazuje panel urządzeń z dowolnej aplikacji.
//! Odpowiednik jednorazowego klawisza z Safely Remove (tam domyślnie Win+S) oraz Hot Eject.
//!
//! Moduł jest celowo odizolowany: jeśli API crate `global-hotkey` zmieni się między wersjami,
//! poprawka dotyczy tylko tego pliku.

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

/// Rejestracja klawisza — trzymamy menedżera i klawisz przy życiu przez cały czas działania aplikacji.
pub struct HotkeyRegistration {
    _manager: GlobalHotKeyManager,
    _hotkey: HotKey,
}

/// Parsuje specyfikację z konfiguracji, np. `Ctrl+Alt+E`, `Win+S`, `Ctrl+Shift+F5`.
/// Zwraca `None` dla pustej/błędnej specyfikacji (gorący klawisz wyłączony).
pub fn install(spec: &str) -> Option<HotkeyRegistration> {
    let (modifiers, code) = parse_spec(spec)?;
    let manager = GlobalHotKeyManager::new().ok()?;
    let hotkey = HotKey::new(Some(modifiers), code);
    manager.register(hotkey).ok()?;
    Some(HotkeyRegistration {
        _manager: manager,
        _hotkey: hotkey,
    })
}

/// Czy od czasu ostatniego sprawdzenia wciśnięto zarejestrowany klawisz.
pub fn poll_pressed() -> bool {
    let mut pressed = false;
    while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
        if event.state == HotKeyState::Pressed {
            pressed = true;
        }
    }
    pressed
}

fn parse_spec(spec: &str) -> Option<(Modifiers, Code)> {
    let spec = spec.trim();
    if spec.is_empty() {
        return None;
    }
    let mut modifiers = Modifiers::empty();
    let mut key_token: Option<String> = None;
    for token in spec.split('+') {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        let lower = token.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "control" => modifiers |= Modifiers::CONTROL,
            "alt" => modifiers |= Modifiers::ALT,
            "shift" => modifiers |= Modifiers::SHIFT,
            "win" | "meta" | "super" | "cmd" | "command" => modifiers |= Modifiers::META,
            other => key_token = Some(other.to_owned()),
        }
    }
    let code = parse_key(key_token.as_deref()?)?;
    Some((modifiers, code))
}

fn parse_key(token: &str) -> Option<Code> {
    let upper = token.to_ascii_uppercase();
    // Litery A–Z.
    if upper.len() == 1 {
        let c = upper.chars().next()?;
        return Some(match c {
            'A' => Code::KeyA,
            'B' => Code::KeyB,
            'C' => Code::KeyC,
            'D' => Code::KeyD,
            'E' => Code::KeyE,
            'F' => Code::KeyF,
            'G' => Code::KeyG,
            'H' => Code::KeyH,
            'I' => Code::KeyI,
            'J' => Code::KeyJ,
            'K' => Code::KeyK,
            'L' => Code::KeyL,
            'M' => Code::KeyM,
            'N' => Code::KeyN,
            'O' => Code::KeyO,
            'P' => Code::KeyP,
            'Q' => Code::KeyQ,
            'R' => Code::KeyR,
            'S' => Code::KeyS,
            'T' => Code::KeyT,
            'U' => Code::KeyU,
            'V' => Code::KeyV,
            'W' => Code::KeyW,
            'X' => Code::KeyX,
            'Y' => Code::KeyY,
            'Z' => Code::KeyZ,
            '0' => Code::Digit0,
            '1' => Code::Digit1,
            '2' => Code::Digit2,
            '3' => Code::Digit3,
            '4' => Code::Digit4,
            '5' => Code::Digit5,
            '6' => Code::Digit6,
            '7' => Code::Digit7,
            '8' => Code::Digit8,
            '9' => Code::Digit9,
            _ => return None,
        });
    }
    // Klawisze funkcyjne i specjalne.
    Some(match upper.as_str() {
        "F1" => Code::F1,
        "F2" => Code::F2,
        "F3" => Code::F3,
        "F4" => Code::F4,
        "F5" => Code::F5,
        "F6" => Code::F6,
        "F7" => Code::F7,
        "F8" => Code::F8,
        "F9" => Code::F9,
        "F10" => Code::F10,
        "F11" => Code::F11,
        "F12" => Code::F12,
        "ESCAPE" | "ESC" => Code::Escape,
        "SPACE" => Code::Space,
        "ENTER" => Code::Enter,
        "TAB" => Code::Tab,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_combo() {
        let (mods, code) = parse_spec("Ctrl+Alt+E").unwrap();
        assert!(mods.contains(Modifiers::CONTROL));
        assert!(mods.contains(Modifiers::ALT));
        assert_eq!(code, Code::KeyE);
    }

    #[test]
    fn parses_function_key_and_rejects_garbage() {
        assert_eq!(parse_spec("shift+f5").unwrap().1, Code::F5);
        assert!(parse_spec("").is_none());
        assert!(parse_spec("Ctrl+Alt+NieMaTakiego").is_none());
    }
}
