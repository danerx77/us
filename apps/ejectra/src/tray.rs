//! Ikona w zasobniku systemowym (Windows/macOS).
//!
//! Na Linuksie pod egui (winit, bez GTK) stabilna ikona zasobnika wymaga osobnego wątku GTK —
//! świadomie pomijamy ją poza Windows w v1 (patrz porownania.md: program celuje w Windows).
//! Lewy klik ikony przełącza widoczność okna (tak działa Safely Remove i Let Go).
//! Prawy klik rozwija menu: pokaż/ukryj panel, odśwież urządzenia, zakończ aplikację.
//!
//! UWAGA (Win32/tray-icon): ikonę trzeba utworzyć na wątku i w momencie, gdy pętla zdarzeń
//! już działa — dlatego `install()` wywołujemy dopiero w closure `eframe` (CreationContext),
//! a nie przed `run_native`. Wcześniejsze tworzenie skutkowało niewidoczną ikoną.

/// Akcja z zasobnika wyciągnięta w bieżącej klatce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    /// Lewy klik ikony albo pozycja menu „Pokaż / ukryj panel”.
    TogglePanel,
    /// Pozycja menu „Odśwież listę urządzeń”.
    Refresh,
    /// Pozycja menu „Zakończ Ejectrę” — prawdziwe wyjście, nie schowanie do zasobnika.
    Quit,
}

/// Uchwyt ikony zasobnika — musi żyć tak długo, jak aplikacja (inaczej ikona znika).
pub struct Tray {
    _inner: tray_icon::TrayIcon,
    show_id: Option<tray_icon::menu::MenuId>,
    refresh_id: Option<tray_icon::menu::MenuId>,
    quit_id: Option<tray_icon::menu::MenuId>,
}

impl Tray {
    /// Opróżnia kolejki zdarzeń zasobnika i menu; zwraca pierwszą (lub najważniejszą) akcję.
    pub fn poll_action(&mut self) -> Option<TrayAction> {
        use tray_icon::menu::MenuEvent;
        use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};

        let mut action: Option<TrayAction> = None;
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                action = Some(TrayAction::TogglePanel);
            }
        }
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            let id = event.id();
            if self.quit_id.as_ref() == Some(id) {
                return Some(TrayAction::Quit);
            }
            if self.refresh_id.as_ref() == Some(id) {
                action = Some(TrayAction::Refresh);
            } else if self.show_id.as_ref() == Some(id) && action.is_none() {
                action = Some(TrayAction::TogglePanel);
            }
        }
        action
    }
}

/// Buduje menu prawego przycisku; zwraca menu wraz z ID pozycji (do rozpoznawania zdarzeń).
#[cfg(not(target_os = "linux"))]
fn build_menu() -> Option<(
    tray_icon::menu::Menu,
    tray_icon::menu::MenuId,
    tray_icon::menu::MenuId,
    tray_icon::menu::MenuId,
)> {
    use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem};

    let menu = Menu::new();
    let show = MenuItem::new("Pokaż / ukryj panel", true, None::<&str>);
    let refresh = MenuItem::new("Odśwież listę urządzeń", true, None::<&str>);
    let quit = MenuItem::new("Zakończ Ejectrę", true, None::<&str>);
    let ids = (show.id().clone(), refresh.id().clone(), quit.id().clone());
    menu.append(&show).ok()?;
    menu.append(&PredefinedMenuItem::separator()).ok()?;
    menu.append(&refresh).ok()?;
    menu.append(&PredefinedMenuItem::separator()).ok()?;
    menu.append(&quit).ok()?;
    Some((menu, ids.0, ids.1, ids.2))
}

/// Instaluje ikonę zasobnika z tooltipem; błędy (np. brak shella) zwracają `None` zamiast paniki —
/// aplikacja działa dalej tylko z oknem, a zamknięcie okna NIE chowa jej do zasobnika
/// (logika w `main.rs` sprawdza obecność ikony).
pub fn install() -> Option<Tray> {
    #[cfg(target_os = "linux")]
    {
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        use tray_icon::{Icon, TrayIconBuilder};

        let (rgba, width, height) = crate::icon::tray_icon_rgba();
        let make_icon = |rgba: &[u8]| Icon::from_rgba(rgba.to_vec(), width, height).ok();

        // Próba 1: z menu prawego przycisku.
        if let Some(icon) = make_icon(&rgba) {
            let mut builder = TrayIconBuilder::new()
                .with_tooltip("Ejectra — bezpieczne odłączanie USB (klik: panel, prawy klik: menu)")
                .with_icon(icon);
            let mut ids = (None, None, None);
            if let Some((menu, show_id, refresh_id, quit_id)) = build_menu() {
                builder = builder.with_menu(Box::new(menu));
                ids = (Some(show_id), Some(refresh_id), Some(quit_id));
            }
            if let Ok(inner) = builder.build() {
                return Some(Tray {
                    _inner: inner,
                    show_id: ids.0,
                    refresh_id: ids.1,
                    quit_id: ids.2,
                });
            }
        }
        // Próba 2 (fallback): sama ikona bez menu — czasem shell odrzuca menu.
        let icon = make_icon(&rgba)?;
        let inner = TrayIconBuilder::new()
            .with_tooltip("Ejectra — bezpieczne odłączanie USB")
            .with_icon(icon)
            .build()
            .ok()?;
        Some(Tray {
            _inner: inner,
            show_id: None,
            refresh_id: None,
            quit_id: None,
        })
    }
}
