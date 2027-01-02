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
tree-search-channels = In Kanälen suchen
    .hint = Die Eingabe wird in den Namen und Kommentaren der Kanäle gesucht. Ein weiterer Klick sucht überall.
tree-search-files = In Dateien suchen
    .hint = Die Eingabe wird in den Namen der Dateien gesucht: Alle Kanäle einer gefundenen Datei werden aufgelistet. Ein weiterer Klick sucht überall.
tree-search-groups = In Gruppen suchen
    .hint = Die Eingabe wird in den Gruppen der Dateien und in den ihnen übergeordneten gesucht: Alle Kanäle einer gefundenen Gruppe werden aufgeführt. Ein weiterer Klick sucht überall.
tree-search-units = In Einheiten suchen
    .hint = Die Eingabe wird in den Einheiten der Kanäle gesucht. Ein weiterer Klick sucht überall.

tree-open = Geöffnete Dateien
tree-files = Dateien
tree-groups = Gruppen
tree-units = Einheiten
tree-channels = Kanäle
tree-none = Keine
tree-list = Liste
tree-custom = Eigene
tree-levels-hint = Klicken zum Ein- und Ausschalten, ziehen zum Umordnen
tree-sort = Sort.
    .hint = Wonach die Kanäle und ihre Gruppen sortiert sind
tree-ascending = Aufsteigend
tree-descending = Absteigend
tree-tabs = Reiter
    .hint = Ein Reiter für jede Datei, jede Gruppe, jede Einheit oder jeden Kanalnamen: Aufgelistet wird nur, was zum geöffneten Reiter gehört
tree-tabs-all = Alle
tree-tabs-several = Strg+Klick öffnet mehrere
tree-tabs-more = {$n} weitere: Mit der Suche finden Sie sie
tree-color = Farbe
    .hint = Was in allem Eingeschalteten übereinstimmt, hat in der Liste dieselbe Farbe
tree-label = Beschriftung
    .hint = Was in der Zeile eines Kanals steht, in dieser Reihenfolge. Was der Baum schon darüber sagt, entfällt
tree-dim-file = Datei
tree-dim-group = Gruppe
tree-dim-channel = Kanal
tree-dim-unit = Einheit
tree-filter-only = Nur { $count ->
            [one] 1 Kanal
           *[other] {$count} Kanäle
        }
tree-filter-hidden = { $count ->
            [one] 1 Kanal
           *[other] {$count} Kanäle
        } ausgeblendet
tree-filter-reset = Filter zurücksetzen
tree-filter-menu = Filter
tree-plot-menu = Darstellen
tree-expand = Aufklappen
tree-collapse = Einklappen
tree-expand-all = Alle aufklappen
tree-collapse-all = Alle einklappen
    .disabled = In der Liste sind keine Gruppen
tree-select-visible = Alle auswählen
    .hint = Jeden Kanal auswählen, der jetzt aufgelistet ist
tree-hide-selected = Ausblenden
tree-exclusive = Nur diese anzeigen
tree-plot-own = Jeden für sich
tree-plot-unit = Jede Einheit auf einer Achse
tree-plot-name = Jeden Namen auf einer Achse
tree-plot-one = Alle auf einer Achse
tree-same-name = Gleicher Name in allen Dateien
tree-failed = fehlgeschlagen
tree-no-unit = (keine Einheit)
tree-no-group = (keine Gruppe)
tree-quantity = Größe
tree-any-quantity = Alle Größen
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
