//! Test only (the `dev-say` feature, never in a build for users): each line of
//! `%LOCALAPPDATA%\ProjectOASIS\dev-say.txt` runs as a spoken command, so a test can drive OASIS
//! without a microphone. The file is removed once read.

pub fn take() -> Vec<String> {
    let Some(dir) = std::env::var_os("LOCALAPPDATA") else { return Vec::new() };
    let path = std::path::Path::new(&dir).join("ProjectOASIS").join("dev-say.txt");
    let Ok(text) = std::fs::read_to_string(&path) else { return Vec::new() };
    let _ = std::fs::remove_file(&path);
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect()
}

/// Test only: keep a page's list as `%LOCALAPPDATA%\ProjectOASIS\dev-pages\<name>.txt`, to see what
/// a site lists and to compare models on it later.
pub fn keep(name: &str, text: &str) {
    let Some(dir) = std::env::var_os("LOCALAPPDATA") else { return };
    let dir = std::path::Path::new(&dir).join("ProjectOASIS").join("dev-pages");
    let file: String = name.chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).collect();
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(dir.join(format!("{file}.txt")), text);
    }
}
