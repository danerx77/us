//! Ikona w zasobniku systemowym (Windows/macOS).
//!
//! Na Linuksie pod egui (winit, bez GTK) stabilna ikona zasobnika wymaga osobnego wątku GTK —
//! świadomie pomijamy ją poza Windows w v1 (patrz porownania.md: program celuje w Windows).
//! Lewy klik ikony przełącza widoczność okna (tak działa Safely Remove i Let Go).

/// Uchwyt ikony zasobnika — musi żyć tak długo, jak aplikacja (inaczej ikona znika).
pub struct Tray {
    _inner: tray_icon::TrayIcon,
}

/// Instaluje ikonę zasobnika z tooltipem; błędy (np. brak shella) zwracają `None` zamiast paniki —
/// aplikacja działa dalej tylko z oknem.
pub fn install() -> Option<Tray> {
    #[cfg(target_os = "linux")]
    {
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        let (rgba, width, height) = crate::icon::tray_icon_rgba();
        let icon = tray_icon::Icon::from_rgba(rgba, width, height).ok()?;
        let tray = tray_icon::TrayIconBuilder::new()
            .with_tooltip("Ejectra — bezpieczne odłączanie USB")
            .with_icon(icon)
            .build()
            .ok()?;
        Some(Tray { _inner: tray })
    }
}

/// Sprawdza (i opróżnia) kolejkę zdarzeń zasobnika; `true` = użytkownik kliknął ikonę.
pub fn poll_click() -> bool {
    use tray_icon::TrayIconEvent;
    let mut clicked = false;
    while let Ok(event) = TrayIconEvent::receiver().try_recv() {
        if matches!(event, TrayIconEvent::Click { .. }) {
            clicked = true;
        }
    }
    clicked
}
