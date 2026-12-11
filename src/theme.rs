//! Terminal colour schemes.

use eframe::egui::Color32;

pub struct Scheme {
    pub name: &'static str,
    pub background: Color32,
    pub foreground: Color32,
    pub cursor: Color32,
    pub selection: Color32,
    /// The 16 ANSI colours.
    pub ansi: [u32; 16],
}

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

impl Scheme {
    pub fn ansi(&self, index: usize) -> Color32 {
        rgb(self.ansi[index & 15])
    }
}

const STANDARD: [u32; 16] = [
    0x1c1f26, 0xcd4a4a, 0x4eb05c, 0xc7a23a, 0x4a7fd6, 0xa862c4, 0x3aa7b5, 0xc4c8d0, 0x686f7d,
    0xf06c6c, 0x71d47f, 0xecc85a, 0x6fa3f5, 0xcb85e6, 0x5ccbda, 0xf4f6fa,
];
const SOLARIZED: [u32; 16] = [
    0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5, 0x586e75,
    0xcb4b16, 0x859900, 0xb58900, 0x268bd2, 0x6c71c4, 0x2aa198, 0x93a1a1,
];

const fn scheme(
    name: &'static str,
    background: u32,
    foreground: u32,
    cursor: u32,
    selection: u32,
    ansi: [u32; 16],
) -> Scheme {
    Scheme {
        name,
        background: rgb(background),
        foreground: rgb(foreground),
        cursor: rgb(cursor),
        selection: rgb(selection),
        ansi,
    }
}

pub const SCHEMES: &[Scheme] = &[
    scheme("Dark", 0x101216, 0xd0d4da, 0xd0d4da, 0x2d4f7c, STANDARD),
    scheme(
        "Desert",
        0x333333,
        0xffffff,
        0xf0e68c,
        0x6b6b2f,
        [
            0x4d4d4d, 0xff6b6b, 0x9acd32, 0xf0e68c, 0x87ceeb, 0xffa0a0, 0xffd700, 0xf5deb3,
            0x7f7f7f, 0xff8787, 0x98fb98, 0xffff9e, 0xadd8ff, 0xffc0c0, 0xffe34d, 0xffffff,
        ],
    ),
    scheme(
        "Light",
        0xffffff,
        0x1f2328,
        0x1f2328,
        0xbcd6fb,
        [
            0x24292f, 0xcf222e, 0x116329, 0x7d4e00, 0x0969da, 0x8250df, 0x1b7c83, 0x6e7781,
            0x57606a, 0xa40e26, 0x1a7f37, 0x633c01, 0x218bff, 0xa475f9, 0x3192aa, 0x8c959f,
        ],
    ),
    scheme(
        "Solarized Dark",
        0x002b36,
        0x93a1a1,
        0x93a1a1,
        0x0f4b5a,
        SOLARIZED,
    ),
    scheme(
        "Solarized Light",
        0xfdf6e3,
        0x586e75,
        0x586e75,
        0xd9d2c0,
        SOLARIZED,
    ),
    scheme(
        "Dracula",
        0x282a36,
        0xf8f8f2,
        0xf8f8f2,
        0x44475a,
        [
            0x21222c, 0xff5555, 0x50fa7b, 0xf1fa8c, 0xbd93f9, 0xff79c6, 0x8be9fd, 0xf8f8f2,
            0x6272a4, 0xff6e6e, 0x69ff94, 0xffffa5, 0xd6acff, 0xff92df, 0xa4ffff, 0xffffff,
        ],
    ),
    scheme(
        "Nord",
        0x2e3440,
        0xd8dee9,
        0xd8dee9,
        0x434c5e,
        [
            0x3b4252, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x88c0d0, 0xe5e9f0,
            0x4c566a, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x8fbcbb, 0xeceff4,
        ],
    ),
    scheme(
        "Green on Black",
        0x000000,
        0x33ff66,
        0x33ff66,
        0x14532d,
        STANDARD,
    ),
];

pub fn find(name: &str) -> &'static Scheme {
    SCHEMES
        .iter()
        .find(|s| s.name == name)
        .unwrap_or(&SCHEMES[0])
}
