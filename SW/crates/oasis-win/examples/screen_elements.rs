//! Probe for screen control: read a window's controls and time it.
//! `cargo run -p oasis-win --example screen_elements -- <window handle>` (decimal), e.g. from
//! PowerShell `(Get-Process WhatsApp.Root).MainWindowHandle`.
fn main() {
    let hwnd: isize = std::env::args().nth(1).and_then(|a| a.parse().ok()).expect("window handle");
    let reader = oasis_win::uia::FieldReader::new();
    for round in 0..2 {
        let t = std::time::Instant::now();
        let (_, found) = reader.screen_elements(oasis_win::window::WindowId(hwnd), std::time::Duration::from_secs(40));
        println!("round {round}: {} controls in {} ms", found.len(), t.elapsed().as_millis());
        if round == 1 {
            for e in found.iter().take(60) {
                println!("  {:10} {:?} {}{}", e.role, e.rect, e.name.chars().take(50).collect::<String>(), if e.focused { " [focus]" } else { "" });
            }
        }
    }
}
