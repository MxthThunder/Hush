//! Skins: ready-made looks for the cards. Built-in skins live here; your own
//! are `.toml` files in the `skins` folder next to hush.exe, each holding an
//! `[appearance]` section (Settings > Skins > "Save current look" makes one).

use serde::{Deserialize, Serialize};

use crate::config::{skins_dir, strs, Appearance};

#[derive(Clone)]
pub struct Skin {
    pub name: String,
    pub look: Appearance,
    pub builtin: bool,
}

#[derive(Deserialize, Serialize)]
struct SkinFile {
    #[serde(default)]
    name: String,
    appearance: Appearance,
}

const PASTEL: [&str; 5] = ["#f7b9d3", "#d1c3eb", "#bfe3f8", "#dab9d6", "#fdd0df"];
const NEON: [&str; 5] = ["#ff6ad5", "#8b7bff", "#5ce1ff", "#c77dff", "#7dffb3"];
const OCEAN: [&str; 5] = ["#9fd8f5", "#b9c8f7", "#a7e8e1", "#c5b8f0", "#8fc1e9"];
const MINT: [&str; 5] = ["#b8ecd7", "#c9f2e6", "#a8dcc9", "#d4f5e9", "#9fd9c3"];

fn look(layout: &str, radius: f32, bg: &str, border: &str, text: &str, muted: &str, accents: &[&str]) -> Appearance {
    Appearance {
        layout: layout.into(),
        corner_radius: radius,
        background: bg.into(),
        border: border.into(),
        text: text.into(),
        muted: muted.into(),
        accents: strs(accents),
        ..Appearance::default()
    }
}

pub fn builtin() -> Vec<Skin> {
    let mk = |name: &str, look: Appearance| Skin { name: name.into(), look, builtin: true };
    let mut pill = look("pill", 24.0, "#e3f2fbf7", "#bfe3f8", "#1f2a33", "#4f6573", &OCEAN);
    pill.width = 380.0;
    let mut minimal = look("minimal", 10.0, "#fcfafdf5", "#ece4f0", "#231d29", "#7a6c84", &PASTEL);
    minimal.show_avatar = false;
    let mut glass = look("card", 18.0, "#1d1b26a6", "#ffffff38", "#f7f3fb", "#c9bfd6", &PASTEL);
    glass.shadow = false;
    let mut neon = look("pill", 24.0, "#120f1aee", "#8b7bff80", "#f4f0ff", "#a99bd6", &NEON);
    neon.width = 380.0;
    let mut mono = look("minimal", 4.0, "#111114f5", "#2a2a30", "#f2f2f4", "#9a9aa3", &["#e8e8ec", "#c8c8d0", "#a8a8b4", "#d8d8e0", "#b8b8c4"]);
    mono.show_avatar = false;
    mono.font = "Cascadia Code".into();
    mono.title_size = 12.5;
    mono.body_size = 11.5;
    vec![
        mk("Pastel", Appearance::default()),
        mk("Bubblegum", look("bubble", 18.0, "#fdd0dff7", "#f7b9d3", "#3a1f2c", "#7d4f64", &PASTEL)),
        mk("Sky pill", pill),
        mk("Minimal", minimal),
        mk("Midnight", look("card", 14.0, "#1e1b24f2", "#3a3344", "#f3eef7", "#a99bb5", &PASTEL)),
        mk("Glass", glass),
        mk("Neon", neon),
        mk("Mint", look("bubble", 16.0, "#e6f7f0f7", "#b8ecd7", "#17302a", "#4d6e64", &MINT)),
        mk("Mono", mono),
    ]
}

fn slug(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).collect();
    let s = s.trim().to_string();
    if s.is_empty() { "skin".into() } else { s }
}

/// Built-in skins followed by the user's own.
pub fn all() -> Vec<Skin> {
    let mut list = builtin();
    if let Ok(dir) = std::fs::read_dir(skins_dir()) {
        let mut files: Vec<_> = dir.flatten().map(|e| e.path()).filter(|p| p.extension().map(|e| e == "toml").unwrap_or(false)).collect();
        files.sort();
        for p in files {
            let Ok(text) = std::fs::read_to_string(&p) else { continue };
            match toml::from_str::<SkinFile>(&text) {
                Ok(f) => {
                    let name = if f.name.trim().is_empty() {
                        p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
                    } else {
                        f.name
                    };
                    list.push(Skin { name, look: f.appearance, builtin: false });
                }
                Err(e) => crate::log(&format!("skin {}: {e}", p.display())),
            }
        }
    }
    list
}

/// Saves a look as a new skin file and returns its name.
pub fn save_new(look: &Appearance) -> Option<String> {
    let dir = skins_dir();
    let _ = std::fs::create_dir_all(&dir);
    let taken: Vec<String> = all().into_iter().map(|s| s.name.to_ascii_lowercase()).collect();
    let name = (1..1000).map(|i| format!("My skin {i}")).find(|n| !taken.contains(&n.to_ascii_lowercase()))?;
    let file = SkinFile { name: name.clone(), appearance: look.clone() };
    let text = toml::to_string_pretty(&file).ok()?;
    let header = "# Hush skin. Put this file in the \"skins\" folder next to hush.exe to use it.\n\n";
    std::fs::write(dir.join(format!("{}.toml", slug(&name))), format!("{header}{text}")).ok()?;
    Some(name)
}

/// Deletes one of the user's skin files.
pub fn delete(name: &str) {
    if let Ok(dir) = std::fs::read_dir(skins_dir()) {
        for p in dir.flatten().map(|e| e.path()) {
            let Ok(text) = std::fs::read_to_string(&p) else { continue };
            let n = toml::from_str::<SkinFile>(&text)
                .ok()
                .map(|f| f.name)
                .filter(|n| !n.trim().is_empty())
                .or_else(|| p.file_stem().map(|s| s.to_string_lossy().to_string()));
            if n.as_deref() == Some(name) {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

/// Accent palettes offered in Settings > Colours.
pub fn palettes() -> Vec<(&'static str, Vec<String>)> {
    vec![
        ("Pastel", strs(&PASTEL)),
        ("Neon", strs(&NEON)),
        ("Ocean", strs(&OCEAN)),
        ("Mint", strs(&MINT)),
        ("Berry", strs(&["#e87aa4", "#b06ab3", "#f2a7c3", "#9d6bd1", "#d98bd0"])),
        ("Mono", strs(&["#e8e8ec", "#c8c8d0", "#a8a8b4", "#d8d8e0", "#b8b8c4"])),
    ]
}

/// Swatches offered for each colour slot.
pub fn swatches(slot: u8) -> Vec<&'static str> {
    match slot {
        // background
        0 => vec![
            "#f3dff2", "#fdd0df", "#e3f2fb", "#e6f7f0", "#efe9fb", "#fcfafd", "#ffffff",
            "#1e1b24", "#120f1a", "#1d2330", "#162420", "#111114", "#2a1f2d", "#000000",
        ],
        // border
        1 => vec![
            "#dab9d6", "#f7b9d3", "#bfe3f8", "#b8ecd7", "#d1c3eb", "#ece4f0", "#ffffff",
            "#3a3344", "#8b7bff", "#2a2a30", "#4a3d55", "#5ce1ff", "#ff6ad5", "#000000",
        ],
        // text
        2 => vec!["#2a2233", "#1f2a33", "#17302a", "#3a1f2c", "#000000", "#f3eef7", "#f4f0ff", "#ffffff", "#e3f2fb", "#fdd0df"],
        // secondary text
        _ => vec!["#6b5a74", "#4f6573", "#4d6e64", "#7d4f64", "#7a6c84", "#a99bb5", "#c9bfd6", "#9a9aa3", "#bfe3f8", "#f7b9d3"],
    }
}

pub const FONTS: [&str; 8] = [
    "Segoe UI Variable Text",
    "Segoe UI",
    "Bahnschrift",
    "Cascadia Code",
    "Consolas",
    "Georgia",
    "Trebuchet MS",
    "Comic Sans MS",
];
