//! Ikona w zasobniku systemowym (Windows/macOS).
//!
//! Na Linuksie pod egui (winit, bez GTK) stabilna ikona zasobnika wymaga osobnego wątku GTK —
//! świadomie pomijamy ją poza Windows w v1 (patrz porownania.md: program celuje w Windows).
//! Lewy klik ikony pokazuje małe okno panelu przy zasobniku (jak menu Safely Remove);
//! prawy klik rozwija menu: pokaż/ukryj panel, odśwież urządzenia, zakończ aplikację.
//!
//! UWAGA (Win32/tray-icon): ikonę trzeba utworzyć na wątku i w momencie, gdy pętla zdarzeń
//! już działa — dlatego `install()` wywołujemy dopiero w closure `eframe` (CreationContext),
//! a nie przed `run_native`. Dodatkowo rejestrujemy handlery zdarzeń, które budzą pętlę
//! egui (`request_repaint`) — bez tego klik w ikonę przy ukrytym oknie nie wywoływał
//! kolejnej klatki i panel się nie pokazywał.

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

/// Akcja z zasobnika wyciągnięta w bieżącej klatce.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrayAction {
    /// Lewy klik ikony albo pozycja menu „Pokaż / ukryj panel”.
    /// `Some((x, y))` = współrzędne fizyczne kliknięcia (do popupu przy zasobniku).
    TogglePanel(Option<(f64, f64)>),
    /// Pozycja menu „Odśwież listę urządzeń”.
    Refresh,
    /// Pozycja menu „Zakończ Ejectrę” — prawdziwe wyjście, nie schowanie do zasobnika.
    Quit,
}

/// Kolejki zdarzeń wypełniane przez handlery `set_event_handler` (kanał `receiver()`
/// nie działa, gdy handler jest ustawiony — udokumentowane w tray-icon).
fn tray_queue() -> &'static Mutex<VecDeque<tray_icon::TrayIconEvent>> {
    static QUEUE: OnceLock<Mutex<VecDeque<tray_icon::TrayIconEvent>>> = OnceLock::new();
    QUEUE.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn menu_queue() -> &'static Mutex<VecDeque<tray_icon::menu::MenuEvent>> {
    static QUEUE: OnceLock<Mutex<VecDeque<tray_icon::menu::MenuEvent>>> = OnceLock::new();
    QUEUE.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn drain_tray_events() -> Vec<tray_icon::TrayIconEvent> {
    match tray_queue().lock() {
        Ok(mut queue) => queue.drain(..).collect(),
        Err(poisoned) => poisoned.into_inner().drain(..).collect(),
    }
}

fn drain_menu_events() -> Vec<tray_icon::menu::MenuEvent> {
    match menu_queue().lock() {
        Ok(mut queue) => queue.drain(..).collect(),
        Err(poisoned) => poisoned.into_inner().drain(..).collect(),
    }
}

/// Handlerzy przekierowują zdarzenia do kolejek i budzą pętlę egui — kluczowe przy ukrytym
/// oknie: bez budzenia egui nie rysowałby kolejnej klatki i `poll_action` by nie ruszył.
fn register_handlers(ctx: &egui::Context) {
    use tray_icon::menu::MenuEvent;
    use tray_icon::TrayIconEvent;

    let ctx_tray = ctx.clone();
    TrayIconEvent::set_event_handler(Some(move |event| {
        if matches!(
            event,
            TrayIconEvent::Click { .. } | TrayIconEvent::DoubleClick { .. }
        ) {
            if let Ok(mut queue) = tray_queue().lock() {
                queue.push_back(event);
            }
            ctx_tray.request_repaint();
        }
    }));

    let ctx_menu = ctx.clone();
    MenuEvent::set_event_handler(Some(move |event| {
        if let Ok(mut queue) = menu_queue().lock() {
            queue.push_back(event);
        }
        ctx_menu.request_repaint();
    }));
}

/// Uchwyt ikony zasobnika — musi żyć tak długo, jak aplikacja (inaczej ikona znika).
pub struct Tray {
    _inner: tray_icon::TrayIcon,
    show_id: Option<tray_icon::menu::MenuId>,
    refresh_id: Option<tray_icon::menu::MenuId>,
    quit_id: Option<tray_icon::menu::MenuId>,
}

impl Tray {
    fn new(
        inner: tray_icon::TrayIcon,
        ids: (
            Option<tray_icon::menu::MenuId>,
            Option<tray_icon::menu::MenuId>,
            Option<tray_icon::menu::MenuId>,
        ),
        ctx: &egui::Context,
    ) -> Self {
        register_handlers(ctx);
        Tray {
            _inner: inner,
            show_id: ids.0,
            refresh_id: ids.1,
            quit_id: ids.2,
        }
    }

    /// Opróżnia kolejki zdarzeń zasobnika i menu; zwraca najważniejszą akcję.
    pub fn poll_action(&mut self) -> Option<TrayAction> {
        use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};

        let mut action: Option<TrayAction> = None;
        for event in drain_tray_events() {
            match event {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    position,
                    ..
                }
                | TrayIconEvent::DoubleClick { position, .. } => {
                    action = Some(TrayAction::TogglePanel(Some((position.x, position.y))));
                }
                _ => {}
            }
        }
        for event in drain_menu_events() {
            let id = event.id();
            if self.quit_id.as_ref() == Some(id) {
                return Some(TrayAction::Quit);
            }
            if self.refresh_id.as_ref() == Some(id) {
                action = Some(TrayAction::Refresh);
            } else if self.show_id.as_ref() == Some(id) && action.is_none() {
                action = Some(TrayAction::TogglePanel(None));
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
    let show = MenuItem::new("Pokaż / ukryj panel", true, None);
    let refresh = MenuItem::new("Odśwież listę urządzeń", true, None);
    let quit = MenuItem::new("Zakończ Ejectrę", true, None);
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
pub fn install(ctx: &egui::Context) -> Option<Tray> {
    #[cfg(target_os = "linux")]
    {
        let _ = ctx;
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
                return Some(Tray::new(inner, ids, ctx));
            }
        }
        // Próba 2 (fallback): sama ikona bez menu — czasem shell odrzuca menu.
        let icon = make_icon(&rgba)?;
        let inner = TrayIconBuilder::new()
            .with_tooltip("Ejectra — bezpieczne odłączanie USB")
            .with_icon(icon)
            .build()
            .ok()?;
        Some(Tray::new(inner, (None, None, None), ctx))
    }
}
