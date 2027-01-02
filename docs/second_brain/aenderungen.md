# Änderungen seit dem letzten Commit

Stand: 2027-01-01

Branch `sandbox`. Letzter Commit in multi-viewer: `cc7fac8` *Release: 0.15.0* (2026-12-29). Alles Folgende ist uncommitted. Der Viewer baut gegen plotcore aus dem Fork `a-ma72/plotcore`, Branch `sandbox` (Merge aus `held-lines` und `summary-bucket`), festgenagelt auf `055728f` (`crates/viewer/Cargo.toml`); der lokale `[patch]` in `Cargo.toml` ist auskommentiert. Die geltenden Anforderungen an den Kanalbrowser stehen in [`kanalbrowser.md`](kanalbrowser.md).

## Kanalbrowser

Die linke Spalte ist ein Kanalbrowser statt der bisherigen Dateibaum-Liste mit Häkchen.

- Oben eine Leiste der offenen Dateien, darunter Suche, Liste oder Baum, Reiter, Gruppe, Farbe und Sortierung.
- Zwischen Liste/Baum und dem Reiter sitzt ein quadratischer Button mit Carbon `collapse-all`. Ein Klick klappt alle Knoten zu.
- Suche mit Wildcards. Die Schalter für Kanal, Einheit und Datei sind SVG-Symbole (Kurve, Lineal, Ordner), 80 % der Höhe des Suchfelds. Das × sitzt im Suchfeld. Klick auf den schon gewählten Schalter sucht in allen drei Feldern. Die Diskette bleibt als `search--file.svg` liegen.
- Reiter, Gruppe, Farbe und Sortierung nach Datei, Kanal oder Einheit. Filterchips ohne ×. **Filter zurücksetzen** und **Nur dargestellte Zeitreihen**.
- Auswahl ohne Checkbox: Klick, Strg, Umschalt, Strg+Umschalt. Doppelklick oder Enter stellt dar oder nimmt wieder heraus. Ziehen einer markierten Zeile nimmt die ganze Markierung mit, auch in Analyse und KPI.
- Klick auf einen Gruppenknoten markiert nur diesen Knoten, auch Datei und Einheit. Gleichnamige Knoten unter einem anderen Elternknoten bleiben unmarkiert.
- Kontextmenü auf Knoten: **Aufklappen**, **Einklappen**, **Alle aufklappen**, **Alle auswählen**. Auf einem Kanal außerdem **Ausblenden** und **Exklusiv**. Untermenü **Darstellen** (`alles in eigene Achsen`, `alles in eine Achse`, `jede Einheit in eine Achse`, `jeder Kanalname in eine Achse`, `Gleicher Rohname in allen Dateien`). **Darstellen** auf einem Knoten braucht keine vorherige Auswahl. Filtergleichungen liegen in einem Untermenü.
- Baumregeln: Kanal/Datei hat die Datei als Blatt; Einheit/Kanal hat den Kanal als Blatt; Dateiname am Kanal nur, wenn er nicht schon aus dem Kontext folgt; Einheiten in der Schreibweise der Datei. An Knoten steht der Dateialias kursiv, sobald einer gesetzt ist.
- Die linke Spalte darf bis zwei Drittel der Fensterbreite.
- Vorschläge der Suche folgen dem Suchfeld: Serie und Alias bei Kanälen, Datei bei Dateien, Einheit bei Einheiten.
- Neue Module: `crates/viewer/src/channels.rs`, `channels/list.rs`, `tree/browser.rs`. Icons: `collapse-all.svg`, `search--channel.svg`, `search--unit.svg`, `search--folder.svg`. Die Diskette bleibt als `search--file.svg`.

Der leere Plotbereich sagt: Doppelklicken Sie links eine Zeitreihe, um sie darzustellen, oder ziehen Sie sie hierher.

## Laden

- Die Kanalliste kommt aus dem Header. Eine Datei ist `Ready`, sobald der Header da ist; die Samples kleiner Dateien folgen danach.
- RPC III: Header-Schlüssel liegen in einem Index, nicht in einem linearen Scan. Das Abschneiden gleicher Endwerte liest die Memory-Map ohne Kopie je Kanal.
- RPC III vergleicht die Endwerte bitweise. Eine Folge gleicher NaN am Ende gilt deshalb als Padding und wird abgeschnitten, wie jede andere konstante Folge (gewollt; Test `a_run_of_nan_at_the_end_is_stripped_as_padding` in `crates/rpc3/tests/roundtrip.rs`).
- An der EWP-RSP erscheint die Kanalliste in wenigen Millisekunden, ohne die Samples zu lesen.

## Plot, Highlight und Geschwindigkeit

- Shift, Offset, Scale und die Einheitenumrechnung setzt plotcore mit `setLineTransform`. Die Samples bleiben, die gezeichnete Kurve bewegt sich. Eigene Achsen werden auf den gezeichneten Bereich gelegt (`fit_own_to_drawn`).
- Ein Klick auf eine Kurve wählt denselben Kanal im Browser (`Action::Pick`) und holt die Kurve nach vorn, mit dünnem Saum in einem hellen Ton der Linienfarbe. Der Saum liegt auch um die Marker. Bei gefalteter Sicht liegt er an den Peaks und dezent an den Rändern. Die Linienbreite bleibt.
- Highlight und Abwählen falten nicht den ganzen Plot neu: `amend` behält unveränderte Linien. `same_series` erlaubt eine andere Reihenfolge.
- Liegt der Zeiger in einer gefalteten Füllung, treffen Hover, Klick, Cursor und Tooltip die vordere Linie. Verdeckte Kurven stehen nicht im Tooltip.
- plotcore hält Meshes je Linienstempel. Unveränderte Linien werden nicht neu gemasht. Messung Release, zwei Linien à 4·10⁶ Samples: erste Szene 9,5 ms, Highlight 2,4 ms, Abwählen 1,4 ms, Szene nach Hinzufügen 5,9 ms. Eine 2-Layer-Technik bleibt deshalb weg.
- Eine gefaltete Linie unter zwei Gerätepixeln bleibt eine Spalte breit.

## Y-Achsen

Auf der Y-Achse unter dem Zeiger, in den Zeitschrieben und in der Analyse:

- Linkszug verschiebt diese Achse, Rechtszug skaliert sie. Rechtszug nach unten vergrößert die Spanne, nach oben verkleinert sie.
- Das Rad verschiebt sie, Strg+Rad skaliert sie um die Maus.
- X bleibt fest. Auf der Plotfläche gelten die bisherigen Gesten.
- Das gilt für die gemeinsame Achse und für jede eigene Achse einer Kurve. Bei mehreren eigenen Achsen bewegt sich nur die getroffene.
- Der Zug merkt sich den Druckpunkt, auch wenn die Szene erst im nächsten Frame da ist. Nach einem Schwenk im Plotbereich bleibt der Y-Achsenzug wirksam.
- Die gemeinsame Achse geht über `set_view`. Eine eigene Achse geht über `line_view` und `fig.own`. Die Analyse behält verschobene eigene Fenster über ein Neuzeichnen.

Drop auf eine Y-Achse, in den Zeitschrieben und in der Analyse:

- Pillen und Kanäle fallen auf drei Zonen: Y-Achse, Plotfläche oder Diagramm.
- Jede Y-Achse teilt sich in Fünftel. Das innere 3/5 legt die Kurven auf diese Achse. Das linke oder rechte Fünftel erzeugt eine neue Achse links oder rechts neben der getroffenen. Alle Achsen stehen weiter links der Plotfläche.
- War nur eine Y-Achse da, wechselt der Modus auf mehrere Y-Achsen. Liegen danach alle Kurven auf einer Achse, wechselt der Modus auf gemeinsame Y-Achse.
- Mit gehaltener Alt-Taste nimmt ein Linkszug eine Y-Achse auf, sobald mehr als eine da ist. Beim Ziehen folgt der Glyph `Draggable`. Drop auf eine andere Y-Achse desselben Diagramms gilt mit denselben Fünfteln.
- Der Wechsel auf gemeinsame Y-Achse vergisst die Achsengruppen, damit plotcore wieder eine gemeinsame Achse zeichnet.

plotcore gibt die Y-Achsenkästen in der Szene heraus (`plotcore_y_axis`, ABI 7) und ordnet Seitenachsen mit `axisOrder`.

## plotcore (lokaler Stand)

Uncommitted neben den Viewer-Änderungen:

- `setLineTransform`: Zeit- und Wertabbildung einer Linie, ohne die Samples zu ändern.
- `front` und Linienstempel; `lineGeneration` / `lineId`, damit eine Linie ihre Folds behält, wenn eine andere dazukommt oder wegfällt.
- Szene: Y-Achsen mit Fenster und Kasten; C-API `plotcore_scene_y_axis_count` / `plotcore_scene_y_axis`; Rust `Scene.y_axes`.
- `axisOrder`: wo eine Seitenachse unter den anderen steht, links nach rechts. 0 behält die Reihenfolge der Linien.
- Eine gefaltete Linie unter zwei Gerätepixeln nimmt keine Nachbarspalten dazu.
- `remove_line` und gehaltene Spaltenantworten bleiben bei der richtigen Linie.
- plotcore-egui malt gehaltene Linienformen nach Stempel, außer bei Karten und Scatter-Bildern.

## Review-Fixes (nach dem Code-Review der obigen Änderungen)

- Dateiknoten gehen nach der Datei-ID statt nach dem Namen (`channels/list.rs::file_root_id`). Zwei gleichnamige Dateien sind zwei Knoten; `%` im Namen stört nicht.
- Auf-/Zuklappzustand überlebt das Laden weiterer Dateien (`seen_groups` statt `generation`-Reset). Eine Suche öffnet Gruppen nur einmal; was der Nutzer schließt, bleibt zu.
- Großer Kanal in bestehendem Diagramm: `amendable` bindet `amend` an `INLINE_NS`, sonst `Makers`-Thread.
- `chosen_or_focus` in Listenreihenfolge; `plot_these_by` ohne quadratische Sortierung.
- `Alle auswählen`/`Darstellen` eines Knotens ohne Zeitkanäle und nicht Darstellbares (`is_channel`).
- Rückfrage ab `SELECT_ALL_ASK` auch für `PlotGroup`-Wege (`Confirm::PlotGroups`).
- Y-Achsengesten prüfen `reaches` (Layer/Dialog) und starten nur, wenn der Druckpunkt auf der Achse lag; `drag_axis` ist ein gemeinsamer Helfer in `figure.rs`.
- Enter stellt nichts dar bei Dialog, Menü oder fokussiertem Widget.
- Ergebnisse aus Dateien/Gruppen und Ergebnisse von Ergebnissen erscheinen auch ohne Dateigruppierung (`push_made`, `of_a_file`); `chosen.retain` wirft Ergebnisse nicht mehr weg.
- Aufgeräumt: umgekehrter Baum (`tree/inverted.rs`, `Row::Named`, `RowOf`, Filter `inverted`, `sort_by_name`, `search_comments`) und der alte `build`-Pfad entfernt; toter Code in `figure.rs`, `suggest.rs`, `app.rs` (`let _ = small`); `1 << 40` heißt `layout::ANALYSIS_ITEMS`.
- Der Größenfilter (physikalische Größe) liegt wieder unter **Weitere Optionen**.
- Alt+Zug einer Kurve war träge: `same_line` verglich auch `Member.by` (Shift, Offset, Skalierung), also entfernte `amend` die Linie in jedem Frame und faltete sie neu, große Kanäle gingen sogar in den `Makers`-Thread. Jetzt bleibt die Linie, `LineRecipe::place` setzt nur die Transformation.
- Alt+Linkszug ab einer Y-Achse verschiebt keine Kurve mehr: `drag_axis` schluckt die Events auch bei nur einer Achse, `take_hold` und das Alt-Skalieren per Rad greifen nicht, wenn der Punkt auf einer Y-Achse liegt (`figure::on_y_axis`).
- Tests dazu in `y_axes.rs`: `alt_on_a_y_axis_never_moves_a_curve`, `a_long_curve_moved_by_hand_is_not_made_again`.
- In der Liste klappt nichts: `expand_items` zeichnet **Aufklappen**, **Einklappen**, **Alle aufklappen** deaktiviert, der Button „Alle einklappen“ ist deaktiviert, Dateien und MDF-Gruppen sind dort immer offen und ohne Pfeil. Der Zustand des Baums (`expanded`, `open_groups`) bleibt unberührt. Test: `a_list_has_nothing_closed` (`hdf5.rs`).

## Tests und Doku

- `README.md` beschreibt den Kanalbrowser, die Gesten auf der Y-Achse, die Fünftel beim Drop und den Alt-Zug einer Y-Achse.
- Self-Test, HDF5-, Vorschlags-, Analyse- und Postprocessing-Tests folgen Auswahl statt Häkchen und `drawn_extent`.
- Neu: `crates/viewer/tests/y_axes.rs` (gemeinsame Achse, zwei eigene Achsen, Analyse, Schwenk danach, Wechsel auf gemeinsame Achse, Alt-Drop einer Achse).
- Der Random Walk läuft standardmäßig kurz (2 Walks à 100 Schritte); die lange Variante (8 à 500, ca. 20 Minuten) ist `a_long_walk_is_no_panic_either`, `#[ignore]`, per `cargo test --test random_walk -- --ignored`.
- Neue Tests: gleichnamige Dateien, geschlossene Gruppen bei Suche, Plotreihenfolge, Enter im Dialog, Rückfrage bei Gruppen-Darstellen, langer Kanal im Hintergrund (`hdf5.rs`); Zug über Achse und Dialog über Achse (`y_axes.rs`); Achsengesten der Analyse (`analysis.rs`).
- `cargo test -p multi-viewer --offline` ist am 2027-01-01 durchgelaufen.
- Release-Exe: `target/release/multi-viewer.exe`.

## Dateien in multi-viewer

Geändert: `Cargo.toml`, `Cargo.lock`, `README.md`, `crates/rpc3/src/header.rs`, `crates/rpc3/src/lib.rs`, Viewer-i18n (`tree.ftl`, `plots.ftl`), `analysis/carry.rs`, `analysis/layout.rs`, `analysis/mod.rs`, `analysis/pane.rs`, `app.rs`, `carbon.rs`, `export/picture.rs`, `figure.rs`, `inspector.rs`, `kpi/mod.rs`, `kpi/pane.rs`, `layout.rs`, `lib.rs`, `pane.rs`, `plot_header.rs`, `post/adds.rs`, `self_test.rs`, `sides.rs`, `tree.rs`, `tree/suggest.rs`, `typeahead.rs`, Tests `analysis.rs`, `hdf5.rs`, `postprocessing.rs`, `random_walk.rs`, `suggestions.rs`.

Neu: die Kanalbrowser-Module und Icons oben, `tests/y_axes.rs`, `docs/second_brain/`. Gelöscht: `tree/inverted.rs`.
