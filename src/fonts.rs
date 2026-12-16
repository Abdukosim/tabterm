//! Fonts installed on the system: monospace ones for the terminal and a
//! proportional one for the interface.

use std::collections::BTreeMap;
use std::sync::Arc;

use eframe::egui::{Context, FontData, FontDefinitions, FontFamily};
use fontdb::{Database, ID, Style};
use skrifa::MetadataProvider;

fn has_letters(data: &[u8], index: u32) -> bool {
    skrifa::FontRef::from_index(data, index).is_ok_and(|font| {
        ['M', 'a', '0']
            .iter()
            .all(|&c| font.charmap().map(c).is_some())
    })
}

pub struct SystemFonts {
    database: Database,
    /// Family name to its most regular face.
    families: BTreeMap<String, ID>,
}

impl SystemFonts {
    /// System fonts, and the fonts the user imported into `own`.
    pub fn load(own: &std::path::Path) -> Self {
        let mut database = Database::new();
        database.load_system_fonts();
        database.load_fonts_dir(own);
        let mut best: BTreeMap<String, (u16, ID)> = BTreeMap::new();
        for face in database.faces() {
            // A font the user imported is offered whatever it says about itself.
            let imported = matches!(&face.source, fontdb::Source::File(f) if f.starts_with(own));
            if !(face.monospaced || imported) || face.style != Style::Normal {
                continue;
            }
            let Some((name, _)) = face.families.first() else {
                continue;
            };
            let distance = face.weight.0.abs_diff(400);
            if best.get(name).is_none_or(|(d, _)| distance < *d) {
                best.insert(name.clone(), (distance, face.id));
            }
        }
        // Emoji and symbol fonts also claim to be monospaced.
        let families = best
            .into_iter()
            .map(|(name, (_, id))| (name, id))
            .filter(|(_, id)| database.with_face_data(*id, has_letters).unwrap_or(false))
            .collect();
        Self { database, families }
    }

    /// Copies a font file into `own`. Returns the file name used.
    pub fn import(own: &std::path::Path, source: &std::path::Path) -> anyhow::Result<String> {
        use anyhow::{Context, bail};
        let ext = source
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if !matches!(ext.as_str(), "ttf" | "otf" | "ttc") {
            bail!("Choose a .ttf, .otf or .ttc font file.");
        }
        let bytes = std::fs::read(source).context("cannot read the font file")?;
        if bytes.len() > 50 * 1024 * 1024 {
            bail!("The font file is too big (limit 50 MB).");
        }
        if skrifa::FontRef::from_index(&bytes, 0).is_err() {
            bail!("This file is not a font that can be read.");
        }
        let stem: String = source
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("font")
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' '))
            .collect();
        let name = format!("{}.{ext}", if stem.is_empty() { "font" } else { &stem });
        std::fs::create_dir_all(own).context("cannot create the fonts folder")?;
        std::fs::write(own.join(&name), bytes).context("cannot save the font")?;
        Ok(name)
    }

    pub fn names(&self) -> impl Iterator<Item = &String> {
        self.families.keys()
    }

    fn data(&self, family: &str) -> Option<FontData> {
        let id = *self.families.get(family)?;
        let (bytes, index) = self
            .database
            .with_face_data(id, |data, index| (data.to_vec(), index))?;
        // egui panics on a font it cannot read, so check first.
        if !has_letters(&bytes, index) {
            return None;
        }
        let mut data = FontData::from_owned(bytes);
        data.index = index;
        Some(data)
    }

    /// The first of the usual desktop fonts that is installed.
    fn interface_font(&self) -> Option<FontData> {
        use fontdb::{Family, Query, Stretch, Weight};
        const NAMES: [&str; 9] = [
            "Segoe UI",
            "Inter",
            "Noto Sans",
            "Cantarell",
            "Ubuntu",
            "Roboto",
            "Open Sans",
            "DejaVu Sans",
            "Liberation Sans",
        ];
        NAMES.iter().find_map(|name| {
            let query = Query {
                families: &[Family::Name(name)],
                weight: Weight::NORMAL,
                stretch: Stretch::Normal,
                style: Style::Normal,
            };
            let id = self.database.query(&query)?;
            let (bytes, index) = self
                .database
                .with_face_data(id, |data, index| (data.to_vec(), index))?;
            if !has_letters(&bytes, index) {
                return None;
            }
            let mut data = FontData::from_owned(bytes);
            data.index = index;
            Some(data)
        })
    }

    /// Puts the chosen family in front of the built-in monospace fonts,
    /// which stay as fallback for missing characters.
    pub fn apply(&self, ctx: &Context, family: &str) {
        let mut definitions = FontDefinitions::default();
        if let Some(data) = self.data(family) {
            definitions.font_data.insert("user".into(), Arc::new(data));
            definitions
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .insert(0, "user".into());
        }
        // Menus, buttons and labels use the system's own look.
        if let Some(data) = self.interface_font() {
            definitions
                .font_data
                .insert("interface".into(), Arc::new(data));
            definitions
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "interface".into());
        }
        ctx.set_fonts(definitions);
    }
}
