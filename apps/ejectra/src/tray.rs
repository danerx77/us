//! Ikona w zasobniku systemowym (Windows/macOS).
//!
//! Na Linuksie pod egui (winit, bez GTK) stabilna ikona zasobnika wymaga osobnego wątku GTK —
//! świadomie pomijamy ją poza Windows w v1 (patrz porownania.md: program celuje w Windows).
//! Lewy klik ikony pokazuje małe okno panelu przy zasobniku (jak menu Safely Remove);
//! prawy klik rozwija menu: pokaż/ukryj panel, odśwież urządzenia, zakończ aplikację.
//!
//! UWAGA (Win32/tray-icon): ikonę trzeba utworzyć na wątku i w momencie, gdy pętla zdarzeń
//! już działa — dlatego `install()` wywołujemy dopiero w closure `eframe` (CreationContext).
//! Dodatkowo akcje wykonują handlery `set_event_handler` BEZPOŚREDNIO przez kontekst egui:
//! poleganie wyłącznie na pollingu w `update()` nie działało przy ukrytym oknie (brak klatek),
//! więc klik w ikonę „nic nie robił”. Handlery ustawiają współdzielone flagi atomowe,
//! które `main.rs` odczytuje przy zamykaniu (FORCE_QUIT) i odświeżaniu (REFRESH_REQUESTED).

use std::sync::atomic::{AtomicBool, Ordering};

/// Czy główne okno jest obecnie pokazane (lustro stanu po stronie egui; synchronizowane
/// z `main.rs` przy X/hotkeyu/przycisku Zakończ, przełączane przez kliknięcia w ikonę).
static WINDOW_VISIBLE: AtomicBool = AtomicBool::new(true);
/// Wymuszone wyjście z aplikacji (menu zasobnika „Zakończ Ejectrę”): blok X w `main.rs`
/// nie może wtedy anulować zamknięcia i chować okna do zasobnika.
static FORCE_QUIT: AtomicBool = AtomicBool::new(false);
/// Żądanie odświeżenia listy z menu zasobnika (obsługiwane w `update`).
static REFRESH_REQUESTED: AtomicBool = AtomicBool::new(false);
/// Czy okno zostało pokazane z zasobnika (popup) — główny panel jest wtedy ciemny,
/// jak stopping menu Safely Remove / Zentimo, niezależnie od motywu okna głównego.
static POPUP_MODE: AtomicBool = AtomicBool::new(false);

/// Czy bieżące pokazanie okna przyszło z ikony zasobnika (tryb popup).
pub fn popup_mode() -> bool {
    POPUP_MODE.load(Ordering::SeqCst)
}

/// Czy zażądano wymuszonego wyjścia z menu zasobnika.
pub fn force_quit_requested() -> bool {
    FORCE_QUIT.load(Ordering::SeqCst)
}

/// Synchronizuje lustro widoczności okna (wywoływane z `main.rs` przy X, hotkeyu itd.).
pub fn set_window_visible(visible: bool) {
    WINDOW_VISIBLE.store(visible, Ordering::SeqCst);
    if !visible {
        POPUP_MODE.store(false, Ordering::SeqCst);
    }
}

/// Pobiera (i zeruje) żądanie odświeżenia z menu zasobnika.
pub fn take_refresh_requested() -> bool {
    REFRESH_REQUESTED.swap(false, Ordering::SeqCst)
}

/// Małe okno przy ikonie zasobnika: rozmiar panelu + pozycja nad punktem kliknięcia
/// (współrzędne fizyczne z wydarzenia Win32 przeliczamy na punkty egui przez DPI).
fn show_popup(ctx: &egui::Context, click_pos: Option<(f64, f64)>) {
    WINDOW_VISIBLE.store(true, Ordering::SeqCst);
    POPUP_MODE.store(true, Ordering::SeqCst);
    if let Some((x, y)) = click_pos {
        let ppp = ctx.pixels_per_point();
        let size = egui::vec2(400.0, 480.0);
        let mut origin = egui::pos2(x as f32 / ppp - size.x, y as f32 / ppp - size.y - 44.0);
        origin.x = origin.x.max(0.0);
        origin.y = origin.y.max(0.0);
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(origin));
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.request_repaint();
}

/// Przełącza widoczność okna (klik w ikonę / pozycja menu „Pokaż / ukryj panel”).
fn toggle_window(ctx: &egui::Context, click_pos: Option<(f64, f64)>) {
    let was_visible = WINDOW_VISIBLE.fetch_xor(true, Ordering::SeqCst);
    if was_visible {
        POPUP_MODE.store(false, Ordering::SeqCst);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        ctx.request_repaint();
    } else {
        show_popup(ctx, click_pos);
    }
}

/// Handlerzy wykonują akcje od razu na kontekście egui — nie polegamy na tym,
/// że ukryty viewport wygeneruje kolejną klatkę z pollingiem.
fn register_handlers(
    ctx: &egui::Context,
    show_id: Option<tray_icon::menu::MenuId>,
    refresh_id: Option<tray_icon::menu::MenuId>,
    quit_id: Option<tray_icon::menu::MenuId>,
) {
    use tray_icon::menu::MenuEvent;
    use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};

    let ctx_click = ctx.clone();
    TrayIconEvent::set_event_handler(Some(move |event| match event {
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            position,
            ..
        } => toggle_window(&ctx_click, Some((position.x, position.y))),
        // DoubleClick pomijamy świadomie: pojedynczy Click już przełączył okno.
        _ => {}
    }));

    let ctx_menu = ctx.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let id = event.id();
        if quit_id.as_ref() == Some(id) {
            FORCE_QUIT.store(true, Ordering::SeqCst);
            WINDOW_VISIBLE.store(true, Ordering::SeqCst);
            ctx_menu.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx_menu.send_viewport_cmd(egui::ViewportCommand::Close);
            ctx_menu.request_repaint();
        } else if refresh_id.as_ref() == Some(id) {
            REFRESH_REQUESTED.store(true, Ordering::SeqCst);
            show_popup(&ctx_menu, None);
        } else if show_id.as_ref() == Some(id) {
            toggle_window(&ctx_menu, None);
        }
    }));
}

/// Uchwyt ikony zasobnika — musi żyć tak długo, jak aplikacja (inaczej ikona znika).
pub struct Tray {
    _inner: tray_icon::TrayIcon,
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
        register_handlers(ctx, ids.0, ids.1, ids.2);
        Tray { _inner: inner }
    }

    /// Ustawia dymek (tooltip) ikony — używany m.in. do powiadomienia o nowym urządzeniu USB.
    /// Windows przycina tooltip do ~127 znaków, więc skracamy sami (po znakach, nie bajtach).
    pub fn set_tooltip(&self, text: &str) {
        let truncated: String = text.chars().take(120).collect();
        let _ = self._inner.set_tooltip(Some(truncated));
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
