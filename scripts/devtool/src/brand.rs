//! `devtool brand`: hands the name of the app from brand/brand.json to the Tauri command line, as a configuration laid
//! over src-tauri/tauri.conf.json (decision 0009). The configuration in the repository holds only neutral ids, so a new
//! name changes one file.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

const BRAND: &str = "brand/brand.json";
const OVERLAY: &str = "target/brand.conf.json";

pub fn run() -> Result<(), String> {
    let text = fs::read_to_string(BRAND).map_err(|e| format!("cannot read {BRAND}: {e}"))?;
    let product = product(&text).map_err(|e| format!("{BRAND}: {e}"))?;
    let folder = Path::new(OVERLAY).parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder).map_err(|e| format!("cannot create {}: {e}", folder.display()))?;
    fs::write(OVERLAY, format!("{:#}\n", overlay(&product))).map_err(|e| format!("cannot write {OVERLAY}: {e}"))
}

/// The name must work as a file name, because Windows shortcuts and the setup file carry it.
fn product(brand: &str) -> Result<String, String> {
    let brand: Value = serde_json::from_str(brand).map_err(|e| e.to_string())?;
    let name = brand["product"].as_str().ok_or("\"product\" is missing")?;
    let usable = |c: char| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-');
    if name.is_empty() || name.len() > 40 || name.trim() != name || !name.chars().all(usable) {
        return Err("\"product\" must be 1 to 40 letters, digits, spaces or hyphens".into());
    }
    Ok(name.to_owned())
}

fn overlay(product: &str) -> Value {
    json!({
        "productName": product,
        "bundle": { "publisher": product, "shortDescription": product, "longDescription": format!("{product}, trade mirroring") },
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn the_name_must_work_as_a_file_name() {
        assert_eq!(product(r#"{"product": "New Name 2"}"#).unwrap(), "New Name 2");
        for bad in ["", " Name", "A/B", "A:B", "Näme", "A\"B"] {
            assert!(product(&json!({ "product": bad }).to_string()).is_err(), "{bad}");
        }
        assert!(product("{}").is_err());
        assert!(product("\u{feff}{\"product\": \"A\"}").is_err(), "a byte order mark");
    }

    #[test]
    fn the_overlay_names_the_setup_and_the_windows_app_list() {
        let overlay = overlay("New Name");
        assert_eq!(overlay["productName"], "New Name");
        assert_eq!(overlay["bundle"]["publisher"], "New Name");
    }

    /// "Only minimal changes to rename the app": its name stands in brand/ and in documents, nowhere else.
    #[test]
    fn no_file_of_the_code_holds_the_name_of_the_app() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
        let product = product(&fs::read_to_string(root.join(BRAND)).unwrap()).unwrap().to_lowercase();
        let spellings =
            [product.clone(), product.replace(' ', ""), product.replace(' ', "-"), product.replace(' ', "_")];
        let mut found = Vec::new();
        let mut read = 0;
        for path in code_files(&root) {
            let shown = path.strip_prefix(&root).unwrap().to_string_lossy().to_lowercase();
            let text = fs::read_to_string(&path).unwrap_or_default().to_lowercase();
            read += 1;
            if spellings.iter().any(|name| shown.contains(name) || text.contains(name)) {
                found.push(shown);
            }
        }
        assert!(read > 50, "only {read} files were read");
        assert!(found.is_empty(), "these files hold the name of the app; take it from brand/brand.json: {found:#?}");
    }

    fn code_files(root: &Path) -> Vec<PathBuf> {
        /// Made by tools or holding documents and the brand itself.
        const NOT_CODE: [&str; 11] = [
            ".git",
            ".agent",
            ".dev",
            ".claude",
            "brand",
            "docs",
            "dist",
            "node_modules",
            "target",
            "gen",
            "resources",
        ];
        let mut folders = vec![root.to_path_buf()];
        let mut files = Vec::new();
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap().map(Result::unwrap) {
                let name = entry.file_name().to_string_lossy().into_owned();
                if entry.file_type().unwrap().is_dir() {
                    if !NOT_CODE.contains(&name.as_str()) {
                        folders.push(entry.path());
                    }
                } else if !name.ends_with(".md") && !name.ends_with(".txt") {
                    files.push(entry.path());
                }
            }
        }
        files
    }
}
