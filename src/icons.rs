//! Icons of groups and tools: a built-in glyph with a colour, or an image
//! (PNG, SVG, ICO, DLL, EXE or ZIP) imported into the icons folder.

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

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// A file that can be imported as it is, converted, or opened for its icons.
fn is_icon(path: &Path) -> bool {
    matches!(
        extension(path).as_str(),
        "png" | "svg" | "ico" | "zip" | "dll" | "exe" | "icl" | "ocx" | "cpl"
    )
}

/// A program or library that holds icons as resources (shell32.dll, ...).
pub fn holds_icons(path: &Path) -> bool {
    matches!(
        extension(path).as_str(),
        "dll" | "exe" | "icl" | "ocx" | "cpl"
    )
}

/// An icon ready to be saved: a PNG or an SVG with its file name.
#[derive(Clone)]
pub struct Picture {
    pub name: String,
    pub data: Vec<u8>,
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

/// An .ico file as a PNG (its largest picture).
fn ico_to_png(data: &[u8]) -> Result<Vec<u8>> {
    let picture = image::load_from_memory_with_format(data, image::ImageFormat::Ico)
        .context("not a valid .ico file")?;
    let mut out = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut out, image::ImageFormat::Png)
        .context("cannot convert the icon")?;
    Ok(out.into_inner())
}

/// Checks a PNG or SVG; gives the file name to keep and the data.
fn picture(name: &str, data: Vec<u8>) -> Result<Picture> {
    if data.len() as u64 > MAX_FILE {
        bail!("{name} is larger than 1 MB");
    }
    let stem = Path::new(name)
        .file_stem()
        .and_then(|n| n.to_str())
        .context("the file has no name")?;
    let ext = extension(Path::new(name));
    let (file, data) = match ext.as_str() {
        "svg" => {
            let head = String::from_utf8_lossy(&data[..data.len().min(2048)]).to_lowercase();
            if !head.contains("<svg") {
                bail!("{name} is not a valid image");
            }
            (format!("{stem}.svg"), data)
        }
        "png" => {
            if !data.starts_with(&[0x89, b'P', b'N', b'G']) {
                bail!("{name} is not a valid image");
            }
            (format!("{stem}.png"), data)
        }
        "ico" => (format!("{stem}.png"), ico_to_png(&data)?),
        _ => bail!("{name} is not a PNG, SVG or ICO file"),
    };
    Ok(Picture {
        name: clean_name(&file),
        data,
    })
}

/// The icons of a program or library, as PNG pictures.
fn pe_pictures(stem: &str, bytes: &[u8]) -> Result<Vec<Picture>> {
    let mut out = Vec::new();
    macro_rules! collect {
        ($pe:ident) => {{
            use pelite::$pe::{Pe, PeFile};
            let file = PeFile::from_bytes(bytes).map_err(|e| anyhow::anyhow!("{e}"))?;
            let resources = file.resources().map_err(|e| anyhow::anyhow!("{e}"))?;
            for item in resources.icons().take(2000) {
                let Ok((name, group)) = item else { continue };
                let mut ico = Vec::new();
                if group.write(&mut ico).is_err() {
                    continue;
                }
                if let Ok(png) = ico_to_png(&ico) {
                    out.push(Picture {
                        name: clean_name(&format!("{stem}-{name}.png")),
                        data: png,
                    });
                }
            }
        }};
    }
    if bytes.len() > 4 && bytes.starts_with(b"MZ") {
        let first: Result<()> = (|| {
            collect!(pe64);
            Ok(())
        })();
        if first.is_err() || out.is_empty() {
            let second: Result<()> = (|| {
                collect!(pe32);
                Ok(())
            })();
            if out.is_empty() {
                second?;
            }
        }
    }
    if out.is_empty() {
        bail!("no icons found in this file");
    }
    Ok(out)
}

/// The pictures in an archive of icons.
fn zip_pictures(bytes: &[u8]) -> Result<Vec<Picture>> {
    use std::io::Read;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .context("this is not a valid zip file")?;
    let mut out = Vec::new();
    for i in 0..archive.len().min(2000) {
        let Ok(file) = archive.by_index(i) else {
            continue;
        };
        if !file.is_file() {
            continue;
        }
        // Only the file name counts, never a folder path of the archive.
        let Ok(full) = file.name() else { continue };
        let Some(name) = Path::new(full.as_ref())
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string)
        else {
            continue;
        };
        if !matches!(extension(Path::new(&name)).as_str(), "png" | "svg" | "ico") {
            continue;
        }
        let mut data = Vec::new();
        if file.take(MAX_FILE + 1).read_to_end(&mut data).is_err() {
            continue;
        }
        if let Ok(p) = picture(&name, data) {
            out.push(p);
        }
    }
    if out.is_empty() {
        bail!("no PNG, SVG or ICO pictures in the zip file");
    }
    Ok(out)
}

/// Reads the pictures of one file: a picture, an .ico, a zip of them, or a
/// program or library with icons.
pub fn pictures(file: &Path) -> Result<Vec<Picture>> {
    let meta =
        std::fs::metadata(file).with_context(|| format!("cannot read {}", file.display()))?;
    let name = file
        .file_name()
        .and_then(|n| n.to_str())
        .context("the file has no name")?;
    if holds_icons(file) {
        if meta.len() > 300 * 1024 * 1024 {
            bail!("{name} is too large");
        }
        let stem = file.file_stem().and_then(|n| n.to_str()).unwrap_or("icons");
        return pe_pictures(stem, &std::fs::read(file)?);
    }
    if extension(file) == "zip" {
        if meta.len() > 50 * 1024 * 1024 {
            bail!("{name} is too large");
        }
        return zip_pictures(&std::fs::read(file)?);
    }
    if !is_icon(file) {
        bail!(
            "{} is not a PNG, SVG, ICO, DLL, EXE or ZIP file",
            file.display()
        );
    }
    if meta.len() > MAX_FILE {
        bail!("{} is larger than 1 MB", file.display());
    }
    Ok(vec![picture(name, std::fs::read(file)?)?])
}

/// Saves a picture into the icons folder. Gives its name.
pub fn save(dir: &Path, picture: &Picture) -> Result<String> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(&picture.name), &picture.data)?;
    Ok(picture.name.clone())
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

/// Copies one file, or every file of a folder, into `dir`. A library with
/// icons is not taken whole here: the caller lets the user choose (see
/// `pictures`). Gives the number of icons imported.
pub fn import(dir: &Path, source: &Path) -> Result<usize> {
    if source.is_dir() {
        let mut count = 0;
        for entry in std::fs::read_dir(source)?.filter_map(Result::ok) {
            let path = entry.path();
            if path.is_file()
                && is_icon(&path)
                && !holds_icons(&path)
                && let Ok(all) = pictures(&path)
            {
                for p in &all {
                    if save(dir, p).is_ok() {
                        count += 1;
                    }
                }
            }
        }
        if count == 0 {
            bail!("no icons in {}", source.display());
        }
        Ok(count)
    } else {
        let all = pictures(source)?;
        for p in &all {
            save(dir, p)?;
        }
        Ok(all.len())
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

    #[test]
    fn zip_ico_and_png_are_imported() {
        use std::io::Write;
        let base = std::env::temp_dir().join(format!("tabterm-zip-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        // A 2x2 icon as a PNG inside an .ico, built with the image crate.
        let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 30, 30, 255]));
        let mut ico = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut ico, image::ImageFormat::Ico)
            .unwrap();
        let ico = ico.into_inner();
        let zip_path = base.join("pack.zip");
        {
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("a/b/red.ico", options).unwrap();
            zip.write_all(&ico).unwrap();
            zip.start_file("../evil.svg", options).unwrap();
            zip.write_all(b"<svg xmlns='x'></svg>").unwrap();
            zip.start_file("readme.txt", options).unwrap();
            zip.write_all(b"no").unwrap();
            zip.finish().unwrap();
        }
        let dir = base.join("icons");
        assert_eq!(import(&dir, &zip_path).unwrap(), 2);
        assert_eq!(list(&dir), ["evil.svg", "red.png"]);
        assert!(!base.join("evil.svg").exists());
        // Anything that is not a library gives a clear error.
        std::fs::write(base.join("x.dll"), "not a pe").unwrap();
        assert!(pictures(&base.join("x.dll")).is_err());
        if let Ok(path) = std::env::var("TABTERM_TEST_PE") {
            let all = pictures(Path::new(&path)).unwrap();
            assert!(!all.is_empty());
            eprintln!("{} icons in {path}", all.len());
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}
