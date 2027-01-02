# Languages

What the viewer says, as [Fluent](https://projectfluent.org) messages: a folder for each language, with
a file for each part of the app. They are in the executable. English is the one that has everything;
what another one lacks is said in English.

A message is in the file that its id begins with: `map-open-folder` is in `map.ftl`. In the code it is
`tr!("map-open-folder")`, and `tr!("toast-more", n = 3)` where something is put into it. What explains it
under the pointer is its attribute `.hint`.

```ftl
toast-more =
        { $n ->
            [one] 1 more message
           *[other] {$n} more messages
        }
```

## Adding a language

1. Copy `en/` to a folder with the code of the language, such as `fr/`, and translate what is behind
   the `=`. Ids, attributes and what is in braces stay. Plurals have the forms that the language
   has: a French one has `[one]` and `*[other]`, a Polish one `[few]` and `[many]` as well.
2. Add it to `LANGUAGES` in [`src/i18n/mod.rs`](../src/i18n/mod.rs), with its code, what it calls itself,
   and its English name, which the AI is told.
3. Run `cargo test -p multi-viewer`. The tests say which ids are missing or too many, which
   variables differ, and which characters the fonts do not have: IBM Plex Sans has Latin, Greek and
   Cyrillic, and no Chinese, Japanese or Arabic. Those would need a font of their own.
4. Run `cargo run -p multi-viewer -- --self-test`. It walks through all of the app in each language, and
   fails where a text is cut off or runs into another one.
5. Scripts have it once they have it in their `TRANSLATIONS`, see
   [their README](../../../scripts/README.md#in-other-languages).

These are in English for everybody: what the AI is told and what its tools return, `--help`,
`--self-test` and `--licenses`, and what the readers of files say is wrong with one.

## How the German is written

Technical, as engineers speak, and with "Sie" where somebody is spoken to. Buttons and entries of
menus are in the infinitive ("Datei öffnen"). Terms that are English in the trade stay so. Quotation
marks are straight, as in English.

| English | German |
|---|---|
| Post Processing, post-processing script | Post Processing, Post-Processing-Skript |
| Highlights, Cursor, KPI, Alias, Offset | the same |
| time series, channel | Zeitreihe, Kanal |
| Time Series, Geospatial, Analysis (tabs) | Zeitreihen, Karte, Analyse |
| plot, group | Diagramm, Gruppe |
| path, on the map | Strecke |
| Shift, Offset, Scale | Zeitversatz, Offset, Skalierung |
| Whole Series, Time Window, Fixed Range | Gesamte Zeitreihe, Zeitfenster, Fester Bereich |
| Stacked, Side by Side | Untereinander, Nebeneinander |
| staircase | Stufenlinie |
| color map | Farbskala |
| sample, sampling rate | Abtastwert, Abtastrate |
| quantity, unit | Größe, Einheit |
| displacement, torque | Weg, Drehmoment |
| message (CAN) | Botschaft |
| AI, AI Chat | KI, KI-Chat |
| tool, knowledge base (AI) | Werkzeug, Wissensbasis |
| Options, Controls, Theme | Optionen, Steuerung, Design |
| tab | Registerkarte |
| Tabs, those that split the list of channels | Reiter |
| left panel | Seitenleiste |
| Channel Browser | Kanal Browser |
| Open Files | Geöffnete Dateien |
| Files, Groups, Units, Channels | Dateien, Gruppen, Einheiten, Kanäle |
| Label, in the row of a channel | Beschriftung |
| Fit | Einpassen |
| Discard, Apply, Cancel, Close | Verwerfen, Übernehmen, Abbrechen, Schließen |
| undo, redo | rückgängig machen, wiederherstellen |
| Ctrl, Shift | Strg, Umschalt |
