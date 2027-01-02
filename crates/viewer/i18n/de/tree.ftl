tree-options = Weitere Optionen
tree-count = {$shown} von {$all} Zeitreihen
tree-remove-all-tables = Alle Tabellen in der geöffneten Registerkarte und ihre KPIs entfernen
tree-remove-all-page = Alle Diagramme aus der geöffneten Registerkarte entfernen
tree-remove-all-plots = Alle Zeitreihen aus dem Diagrammbereich und von der Karte nehmen
tree-remove-all = Alle entfernen
tree-empty = Keine Dateien geöffnet
    .hint = Öffnen Sie MDF-, RPC-III-, Parquet-, HDF5- oder CSV-Dateien, oder ziehen Sie sie in das Fenster.
tree-open-files = Dateien öffnen

tree-confirm-plot = {$n} Zeitreihen darstellen?
    .text = Jede erhält ein eigenes Diagramm. Das Einlesen aller Zeitreihen kann eine Weile dauern.
    .text-groups = Das Einlesen aller Zeitreihen kann eine Weile dauern.
    .go = Alle {$n} darstellen
tree-confirm-add = Skript {$n}-mal ausführen?
    .text = Es wird für jede Quelle einmal ausgeführt. Das kann eine Weile dauern.
    .go = Alle {$n} hinzufügen
tree-search = Suche: eng*temp, speed …
    .hint =
        Platzhalter: * beliebiger Text, ? ein beliebiges Zeichen.
        Mehrere Wörter: Eine Zeitreihe muss alle enthalten.
tree-search-channel = Kanalnamen suchen
tree-search-file = Dateinamen suchen
tree-search-unit = Einheiten suchen
tree-layout-list = Liste
tree-layout-tree = Baum
tree-tabs = Reiter
tree-tabs-none = keine
tree-tabs-all = Alle
tree-group = Gruppe
tree-colour = Farbe
tree-sort-by = Sortierung
tree-sort-asc = aufsteigend
tree-sort-desc = absteigend
tree-dim-file = Datei
tree-dim-channel = Kanal
tree-dim-unit = Einheit
tree-filter-exclusive = {$count} Kanäle exklusiv
tree-filter-hidden = {$count} Kanäle ausgeblendet
tree-filter-reset = Filter zurücksetzen
tree-filter-clear-all = Alle Filter aufheben
tree-filter-menu = Filter
tree-plot-menu = Darstellen
tree-expand = Aufklappen
tree-collapse = Einklappen
tree-expand-all = Alle aufklappen
tree-collapse-all = Alle einklappen
tree-select-visible = Alle auswählen
    .hint = Jeden Kanal wählen, der jetzt gelistet ist
tree-hide-selected = Ausblenden
tree-exclusive = Exklusiv
tree-plot-own = alles in eigene Achsen
tree-plot-unit = jede Einheit in eine Achse
tree-plot-name = jeder Kanalname in eine Achse
tree-plot-one = alles in eine Achse
tree-same-name = Gleicher Rohname in allen Dateien
tree-no-unit = (keine Einheit)
tree-quantity = Größe
tree-any-quantity = Alle Größen
tree-all-files = Alle Dateien
tree-match-case = Groß-/Kleinschreibung beachten
tree-search-aliases = Auch Aliasse durchsuchen
    .hint = Dateien und Zeitreihen werden über ihren Alias und ihren Namen gefunden, sonst nur über ihren Namen. Gilt auch für die Listen zur Auswahl von Kanälen
tree-only-plotted = Nur dargestellte Zeitreihen
tree-only-unclear = Nur Zeitreihen mit unklarer Zeit
tree-hide-text = Zeitreihen ausblenden, die nicht darstellbar sind (Text, Bytes)
tree-hide-empty = Leere Zeitreihen ausblenden
tree-show-groups = Gruppen anzeigen
tree-reset = Optionen zurücksetzen
tree-nothing-found = Keine Zeitreihe entspricht der Suche und den Optionen
tree-file-empty = Keine Zeitreihen in dieser Datei
tree-opening = wird geöffnet…
tree-found = {$found} Datensätze…
tree-reading = wird gelesen…
tree-unclear =
        { $unclear ->
            [one] Bei 1 Zeitreihe
           *[other] Bei {$unclear} Zeitreihen
        } ist die Zeit geschätzt oder fehlt.
        Wählen Sie eine aus, um sie zu prüfen oder festzulegen.
tree-close = Datei schließen
tree-decoded =
        Dekodiert mit {$files}.
        Klicken Sie, um eine weitere DBC-Datei zu laden.
tree-has-can = Die Datei enthält CAN-Frames: Klicken Sie, um eine DBC-Datei zu laden, die sie dekodiert.
tree-decoding = Die CAN-Frames werden dekodiert…
tree-remove-kpis-row = Die zugehörigen KPIs aus den Tabellen entfernen
tree-highlights-hide = Highlights ausblenden
tree-highlights-show = Highlights anzeigen
tree-unplot = Aus dem Diagramm entfernen
tree-plot = Darstellen
tree-kpis-elsewhere = KPIs befinden sich in den Tabellen der Registerkarte "KPIs"
tree-analysis-elsewhere = Nicht über der Zeit: wird in der Registerkarte "Analyse" dargestellt
tree-cannot-plot = {$kind}-Werte sind nicht darstellbar
tree-being-made-with = Wird berechnet: {$doing}
tree-being-made = Wird berechnet
tree-waits = Wartet auf Ausführung
tree-show-file = Dateidetails anzeigen
    .hint = Die zugehörige Datei auswählen: Informationen, Alias und Schließen der Datei
tree-move-back = Zurück zur Quelle verschieben
    .hint = Wieder unter seiner Quelle auflisten
tree-remove-kpis = KPIs entfernen
    .hint = Alles, was daraus berechnet wurde, aus den Tabellen entfernen
tree-set-alias = Alias festlegen…
    .hint = Ein anderer Name, der kursiv vor dem eigentlichen angezeigt wird
tree-remove-alias = Alias entfernen
tree-other-color =
    .hint = Die nächste Farbe für Highlights, die keine anderen verwenden
tree-colors-by-script = Das Skript legt die Farben dieser Highlights fest. Gibt es eine Auswahl, steht sie in seinen Einstellungen
tree-attach = An Zeitachse anheften
    .hint = In allen Diagrammen über der Zeit und auf der Zeitleiste anzeigen
tree-detach = Von Zeitachse lösen
    .hint = Nur in den Diagrammen der zugehörigen Zeitreihe anzeigen
tree-add-to-map = Zur Karte hinzufügen
    .hint = Entlang der Strecke darstellen, in den Farben der Werte
tree-off-map = Von der Karte entfernen
    .hint = Ein vorhandenes Diagramm bleibt erhalten
tree-alias-of-file = Alias der Datei
tree-alias-of-series = Alias der Zeitreihe
tree-alias-none = Keiner
tree-alias-go = Alias festlegen
tree-time-guess = Die Zeit ist geschätzt
tree-tooltip-not-plottable = Nicht darstellbar; wählen Sie die Zeitreihe aus, um Details zu sehen.
tree-tooltip-plot = Doppelklick oder Enter stellt dar · in den Diagrammbereich ziehen
tree-not-opened = Konnte nicht geöffnet werden: {$error}
tree-dbc-attached =
        { $n ->
            [one] Eine DBC-Datei ist an sie angehängt: Wählen Sie die Datei aus, um sie anzuwenden.
           *[other] An sie sind DBC-Dateien angehängt: Wählen Sie die Datei aus, um sie anzuwenden.
        }
tree-facts = {$type} · { $n ->
            [one] 1 Abtastwert
           *[other] {$n} Abtastwerte
        }{$unit}

tree-suggest-series = Zeitreihe
tree-suggest-alias = Alias
tree-suggest-group = Gruppe
tree-suggest-file = Datei
tree-suggest-unit = Einheit
tree-only-group = Gruppe: { $it }
tree-only-group-hint = Nur die Zeitreihen dieser Gruppe sind aufgeführt
tree-only-file = Datei: { $it }
tree-only-file-hint = Nur die Zeitreihen dieser Datei sind aufgeführt
tree-only-take-off = Wieder alle auflisten
