# Interface languages

English is built in, and so is Uzbek (Oʻzbekcha). Choose the language under **Options > Window > Appearance > Language**; it changes at once.

## Language files

A language is one text file in the `lang` folder next to your sessions file (the exact folder is shown under Language, with a **Copy path** button). The file name is the language code: `uz.toml`, `ru.toml`, ...

```toml
name = "Русский"          # shown in the list

[strings]
"Cancel" = "Отмена"
"Save"   = "Сохранить"
```

The left side is the English text of the program, exactly as it is shown; the right side is the translation. A text without a translation stays English, so a file may be partial.

## Add a language

1. Press **New language file**. tabterm writes `lang/new.toml` with every text that can be translated, each with an empty translation.
2. Fill in the translations after the `=` signs, set `name`, and rename the file to a short code (for example `ru.toml`).
3. Choose the language in the list, or press **Reload language** after editing.

A file named like a built-in language (`uz.toml`) adds to it and wins over the built-in text, so you can correct a translation without a new build.
