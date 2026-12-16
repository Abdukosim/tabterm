# Color themes

tabterm ships with several terminal color schemes (Dark, Desert, Light, Solarized, Monokai, ...). Choose one under **Options > Window > Appearance > Colors**.

## Your own theme

A custom theme is one small text file in the `themes` folder next to your sessions file. Options > Window > Appearance shows the exact folder and has a **Copy path** button.

The quickest start:

1. Choose the scheme that is closest to what you want.
2. Press **New theme file from these colors**. tabterm writes `themes/my-<scheme>.toml`.
3. Open the file in any editor and change the colors.
4. Press **Reload themes**. The theme appears in the Colors list.

## File format

```toml
name = "My Monokai"          # shown in the list; must not repeat another name
background = "#272822"
foreground = "#f8f8f2"
cursor     = "#f8f8f0"        # optional (default: foreground)
selection  = "#49483e"        # optional
# 16 colors: black, red, green, yellow, blue, magenta, cyan, white,
# then the same eight in their bright form.
ansi = [
  "#272822", "#f92672", "#a6e22e", "#f4bf75",
  "#66d9ef", "#ae81ff", "#a1efe4", "#f8f8f2",
  "#75715e", "#f92672", "#a6e22e", "#f4bf75",
  "#66d9ef", "#ae81ff", "#a1efe4", "#f9f8f5",
]
```

Colors are written `#rrggbb`. A file with a mistake is skipped, and **Reload themes** names the file and the problem. Themes are read when tabterm starts and when you press Reload.
