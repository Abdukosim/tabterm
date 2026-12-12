//! Icons of groups and tools: a built-in glyph with a colour, or an image
//! (PNG or SVG) imported into the icons folder.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use eframe::egui::{self, Color32, RichText};

/// Glyphs offered for groups. All are part of egui's built-in fonts.
pub const GLYPHS: &[&str] = &[
    "📁", "🖥", "💻", "💾", "🌐", "📡", "🔒", "☁", "⭐", "⚙", "🔥", "🏠", "🔧", "📦", "🐧", "⚠",
    "🔌", "📊",
];

/// Colours offered for glyphs.
pub const COLORS: &[(&str, Color32)] = &[
    ("Amber", Color32::from_rgb(0xe5, 0xa5, 0x0a)),
    ("Orange", Color32::from_rgb(0xf5, 0x7c, 0x00)),
    ("Red", Color32::from_rgb(0xe0, 0x4b, 0x4b)),
    ("Pink", Color32::from_rgb(0xd6, 0x40, 0x9f)),
    ("Purple", Color32::from_rgb(0x8e, 0x5b, 0xd9)),
    ("Blue", Color32::from_rgb(0x3b, 0x82, 0xf6)),
    ("Sky", Color32::from_rgb(0x3d, 0xae, 0xe9)),
    ("Teal", Color32::from_rgb(0x14, 0xb8, 0xa6)),
    ("Green", Color32::from_rgb(0x3f, 0xb9, 0x50)),
    ("Lime", Color32::from_rgb(0xa3, 0xc9, 0x26)),
    ("Brown", Color32::from_rgb(0xa1, 0x72, 0x4a)),
    ("Gray", Color32::from_rgb(0x8b, 0x94, 0x9e)),
];

/// The largest icon file accepted.
const MAX_FILE: u64 = 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub enum Glyph {
    Char(String),
    /// File name in the icons folder.
    Image(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub glyph: Glyph,
    pub color: Color32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            glyph: Glyph::Char(GLYPHS[0].to_string()),
            color: COLORS[0].1,
        }
    }
}

impl Look {
    /// Reads the saved text: `📁 #e5a50a` or `img:name.svg`. Old files hold a
    /// glyph alone.
    pub fn parse(text: &str) -> Self {
        let text = text.trim();
        if let Some(name) = text.strip_prefix("img:") {
            return Self {
                glyph: Glyph::Image(name.to_string()),
                color: COLORS[0].1,
            };
        }
        let mut parts = text.split_whitespace();
        let glyph = parts.next().unwrap_or(GLYPHS[0]).to_string();
        let color = parts
            .next()
            .and_then(parse_color)
            .unwrap_or(Self::default().color);
        Self {
            glyph: Glyph::Char(glyph),
            color,
        }
    }

    pub fn to_text(&self) -> String {
        match &self.glyph {
            Glyph::Image(name) => format!("img:{name}"),
            Glyph::Char(c) => format!(
                "{c} #{:02x}{:02x}{:02x}",
                self.color.r(),
                self.color.g(),
                self.color.b()
            ),
        }
    }

    /// Draws the icon at `size` points.
    pub fn show(&self, ui: &mut egui::Ui, dir: &Path, size: f32) {
        match &self.glyph {
            Glyph::Char(c) => {
                ui.label(RichText::new(c).size(size).color(self.color));
            }
            Glyph::Image(name) => image(ui, dir, name, size),
        }
    }
}

fn parse_color(text: &str) -> Option<Color32> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// An imported image.
pub fn image(ui: &mut egui::Ui, dir: &Path, name: &str, size: f32) {
    // Only plain file names lead into the icons folder.
    if Path::new(name).file_name().and_then(|n| n.to_str()) != Some(name) {
        return;
    }
    let path = dir.join(name);
    ui.add(
        egui::Image::new(format!("file://{}", path.display()))
            .fit_to_exact_size(egui::vec2(size, size)),
    );
}

fn is_icon(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("png") || e.eq_ignore_ascii_case("svg"))
}

/// The imported icons, sorted by name.
pub fn list(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|e| e.path().is_file() && is_icon(&e.path()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

fn clean_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_alphanumeric() || " ._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn import_file(dir: &Path, file: &Path) -> Result<String> {
    let meta =
        std::fs::metadata(file).with_context(|| format!("cannot read {}", file.display()))?;
    if !is_icon(file) {
        bail!("{} is not a PNG or SVG file", file.display());
    }
    if meta.len() > MAX_FILE {
        bail!("{} is larger than 1 MB", file.display());
    }
    let data = std::fs::read(file)?;
    let is_svg = file
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
    let ok = if is_svg {
        let head = String::from_utf8_lossy(&data[..data.len().min(2048)]).to_lowercase();
        head.contains("<svg")
    } else {
        data.starts_with(&[0x89, b'P', b'N', b'G'])
    };
    if !ok {
        bail!("{} is not a valid image", file.display());
    }
    let name = clean_name(
        file.file_name()
            .and_then(|n| n.to_str())
            .context("the file has no name")?,
    );
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(&name), data)?;
    Ok(name)
}

/// Copies one icon file, or every icon file of a folder, into `dir`.
/// Gives the number of icons imported.
pub fn import(dir: &Path, source: &Path) -> Result<usize> {
    if source.is_dir() {
        let mut count = 0;
        for entry in std::fs::read_dir(source)?.filter_map(Result::ok) {
            let path = entry.path();
            if path.is_file() && is_icon(&path) && import_file(dir, &path).is_ok() {
                count += 1;
            }
        }
        if count == 0 {
            bail!("no PNG or SVG files in {}", source.display());
        }
        Ok(count)
    } else {
        import_file(dir, source).map(|_| 1)
    }
}

pub fn remove(dir: &Path, name: &str) {
    if Path::new(name).file_name().and_then(|n| n.to_str()) == Some(name) {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

pub fn dir_of(sessions: &Path) -> PathBuf {
    sessions.with_file_name("icons")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_are_saved_and_read() {
        let look = Look {
            glyph: Glyph::Char("🔥".into()),
            color: Color32::from_rgb(1, 2, 3),
        };
        assert_eq!(look.to_text(), "🔥 #010203");
        assert_eq!(Look::parse(&look.to_text()), look);
        // An old file holds a glyph alone.
        assert_eq!(Look::parse("🖥").glyph, Glyph::Char("🖥".into()));
        assert_eq!(Look::parse("🖥").color, Look::default().color);
        assert_eq!(
            Look::parse("img:a b.svg").glyph,
            Glyph::Image("a b.svg".into())
        );
        assert_eq!(Look::parse("").glyph, Look::default().glyph);
        assert_eq!(Look::parse("📁 #zzzzzz").color, Look::default().color);
    }

    #[test]
    fn icons_are_imported_from_files_and_folders() {
        let base = std::env::temp_dir().join(format!("tabterm-icons-{}", std::process::id()));
        let source = base.join("source");
        let dir = base.join("icons");
        std::fs::create_dir_all(&source).unwrap();
        let png = [0x89, b'P', b'N', b'G', 1, 2, 3];
        std::fs::write(source.join("one.png"), png).unwrap();
        std::fs::write(source.join("two one.svg"), "<svg xmlns='x'></svg>").unwrap();
        std::fs::write(source.join("notes.txt"), "no").unwrap();
        std::fs::write(source.join("fake.png"), "not a png").unwrap();
        assert_eq!(import(&dir, &source).unwrap(), 2);
        assert_eq!(list(&dir), ["one.png", "two one.svg"]);
        assert!(import(&dir, &source.join("notes.txt")).is_err());
        assert!(import(&dir, &source.join("fake.png")).is_err());
        assert_eq!(import(&dir, &source.join("one.png")).unwrap(), 1);
        remove(&dir, "one.png");
        remove(&dir, "../source/notes.txt");
        assert_eq!(list(&dir), ["two one.svg"]);
        assert!(source.join("notes.txt").exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
