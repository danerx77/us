//! Osadza ikonę (ejectra.ico) i informacje o wersji w pliku ejectra.exe (tylko Windows).
//!
//! Ikona jest generowana przez scripts/generate_icon.py i commitowana do repo;
//! ten build script jedynie ją wstrzykuje do zasobow PE przez winres (rc.exe/windres).
//! Jeśli narzędzia zasobow nie ma na maszynie (np. sam linker bez SDK),
//! budowanie NIE jest przerywane — exe powstanie z domyslną ikoną, a ostrzeżenie
//! trafia do wyjscia cargo jako cargo:warning (build.bat to pokaze).

fn main() {
    println!("cargo:rerun-if-changed=ejectra.ico");
    #[cfg(windows)]
    embed_windows_resources();
}

#[cfg(windows)]
fn embed_windows_resources() {
    let icon_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ejectra.ico");
    if !icon_path.exists() {
        println!(
            "cargo:warning=Brak ikony {} — exe powstanie bez ikony. Wygeneruj ją: python scripts/generate_icon.py",
            icon_path.display()
        );
        return;
    }

    let mut res = winres::WindowsResource::new();
    res.set_icon(icon_path.to_str().unwrap_or("ejectra.ico"));
    // Teksty wersji trzymamy w ASCII: rc.exe bywa wybredny wobec UTF-8 w plikach .rc.
    res.set("ProductName", "Ejectra");
    res.set("FileDescription", "Ejectra - safe removal of USB devices");
    res.set("CompanyName", "Ejectra contributors");
    res.set("LegalCopyright", "MIT OR Apache-2.0");
    res.set("FileVersion", "0.1.0.0");
    res.set("ProductVersion", "0.1.0.0");

    if let Err(err) = res.compile() {
        println!(
            "cargo:warning=Nie udalo sie osadzic ikony przez winres ({err}); exe powstanie z domyslna ikona."
        );
    }
}
