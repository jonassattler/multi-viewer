export-png =
    .hint = Pixel, verlustfrei
export-jpg =
    .hint = Pixel, mit geringen Verlusten und ohne Transparenz
export-svg =
    .hint = Formen, in jeder Größe scharf: für Web und Zeichenprogramme
export-pdf =
    .hint = Formen, in jeder Größe scharf: für Dokumente und Druck
export-too-many-pixels = {$w} × {$h} Pixel sind zu viel für ein Bild
export-no-clipboard = die Zwischenablage kann nicht verwendet werden: {$e}
export-bug = das Zeichnen ist fehlgeschlagen (Programmfehler)
export-nothing-to-copy = es gibt nichts zu kopieren
export-nothing-to-show = es gibt nichts anzuzeigen
export-nothing-plotted = Dort gibt es nichts zu sehen: Es ist nichts dargestellt
export-nothing-to-see = es gibt nichts zu sehen
export-copying =
        { $noun ->
            [map] Die Karte
            [tab] Die Registerkarte
            [table] Die Tabelle
           *[plot] Das Diagramm
        } wird kopiert…
export-saving =
        { $noun ->
            [map] Die Karte
            [tab] Die Registerkarte
            [table] Die Tabelle
           *[plot] Das Diagramm
        } wird gespeichert…
export-copied-size = {$named} kopiert, {$w} × {$h} Pixel
export-not-copied =
        { $noun ->
            [map] Die Karte
            [tab] Die Registerkarte
            [table] Die Tabelle
           *[plot] Das Diagramm
        } wurde nicht kopiert: {$e}
export-not-saved =
        { $noun ->
            [map] Die Karte
            [tab] Die Registerkarte
            [table] Die Tabelle
           *[plot] Das Diagramm
        } wurde nicht gespeichert: {$e}
export-tab = Registerkarte
export-plot = Diagramm
export-saved-as = Gespeichert als {$path}
export-saved-many = {$n} { $noun ->
            [map] Karten
            [tab] Registerkarten
            [table] Tabellen
           *[plot] Diagramme
        } in {$folder} gespeichert
export-save-title =
        { $noun ->
            [map] Karte
            [tab] Registerkarte
            [table] Tabelle
           *[plot] Diagramm
        } speichern
export-export-all-title = Alle { $noun ->
            [map] Karten
            [tab] Registerkarten
            [table] Tabellen
           *[plot] Diagramme
        } exportieren
export-corner-auto = Automatisch
export-corner-top-right = Oben rechts
export-corner-top-left = Oben links
export-corner-bottom-right = Unten rechts
export-corner-bottom-left = Unten links
export-still-reading = die Abtastwerte werden noch gelesen
export-nothing-to-draw = es ist nichts zum Zeichnen vorhanden
export-no-figure = das Diagramm konnte nicht erstellt werden
export-ratio-free = Frei
export-copied = In die Zwischenablage kopiert, {$w} × {$h} Pixel
export-it-not-copied = Nicht kopiert: {$e}
export-it-not-saved = Nicht gespeichert: {$why}
export-title-table = Tabelle exportieren
export-title-plot = Diagramm exportieren
export-title-map = Karte exportieren
export-working = In Arbeit…
export-save-all = Alle speichern
export-save = Speichern
export-copy = In die Zwischenablage kopieren
    .disabled = Es kann nur ein einzelnes Bild kopiert werden, nicht eine Datei je { $noun ->
            [table] Tabelle
           *[plot] Diagramm
        }
export-one = Ein Bild
export-each = Je eine Datei
    .hint = Eine Datei je { $noun ->
            [table] Tabelle
           *[plot] Diagramm
        } in einem Ordner, nummeriert und entsprechend benannt
export-one-page =
    .hint = Alle { $noun ->
            [table] Tabellen
           *[plot] Diagramme
        } in der Anordnung der Registerkarte
export-one-all =
    .hint = Alle Diagramme untereinander, über einer gemeinsamen Zeitachse
export-file-type = Dateityp
export-size = Größe
export-title-is-table = Tabellenname als Titel
export-title-is-plot = Diagrammname als Titel
export-title = Titel
export-title-none = Keiner
export-theme-map = Design der Karte
export-theme-table = Design der Tabelle
export-theme-plot = Design des Diagramms
export-watermark = Wasserzeichen
    .hint = Das unter Optionen › Wasserzeichen festgelegte, unabhängig davon, ob es dort eingeschaltet ist
export-more = Weitere Optionen
export-transparent = Transparenter Hintergrund
    .disabled = Ein JPG kann keine transparenten Bereiche enthalten
export-grid = Gitter
export-axes = Achsenbeschriftungen
    .hint = Die Zeit und die Einheit der Werte
export-pins = Fixierte Cursor
    .disabled = Es ist kein Cursor fixiert. Ein Rechtsklick in ein Diagramm fixiert einen
    .disabled-map = Es sind keine Diagramme enthalten
export-highlights =
    .hint = Was Highlight-Skripte gefunden haben
    .disabled = Es sind keine Highlights enthalten
export-no-axes = Eine Karte der Erde hat keine Achsen
export-line-width = Linienbreite
    .hint = Vielfaches der Breite auf dem Bildschirm
export-map-height = Höhe der Karte
    .hint = Anteil der Karte an der Bildhöhe, über den Diagrammen
export-map-part = Kartenausschnitt
export-map-window = Wie im Fenster
    .hint = Was das Fenster derzeit zeigt, und seitlich mehr, falls Platz ist
export-map-all = Alle Strecken
    .hint = Alle Strecken vollständig, so groß wie möglich
export-plots =
    .hint = Alle nicht minimierten Diagramme, unter der Karte
    .disabled = Es ist nichts dargestellt
export-tiles =
    .hint = Die Karte unter den Strecken, mit Quellenangabe
    .disabled = Unter den Strecken liegt keine Karte. Die Liste über der Karte wählt eine aus
export-scale =
    .hint = Maßstab und Nordrichtung
    .disabled = Dies zeigen bereits die Achsen
export-legend-file = Datei in der Legende
export-legend-series = Zeitreihe in der Legende
export-pixels = Pixel
export-millimeters = Millimeter
export-on-screen = Wie auf dem Bildschirm
export-ratio =
    .hint = Breite zu Höhe. "Frei": Beide werden einzeln festgelegt
export-text-size = Textgröße
    .hint = Texte und Linien, die mit dem Bild wachsen
export-resolution = Auflösung
export-names = Namen
export-cannot-draw = Kann nicht gezeichnet werden: {$why}
export-made-larger = Größer als angefordert, damit alles enthalten ist
export-made-higher-map = Höher als angefordert, damit alles lesbar ist
export-made-higher = Höher als angefordert, damit die Diagramme lesbar sind
export-loading = Einige Abtastwerte werden noch gelesen
export-pixels-of = {$w} × {$h} Pixel
export-as-shapes = als Formen gezeichnet
export-title-tab-plots = Registerkarte exportieren: { $n ->
            [one] 1 Diagramm
           *[other] {$n} Diagramme
        }
export-title-tab-tables = Registerkarte exportieren: { $n ->
            [one] 1 Tabelle
           *[other] {$n} Tabellen
        }
export-title-all = Alle exportieren: { $n ->
            [one] 1 Diagramm
           *[other] {$n} Diagramme
        }
export-one-column = Einspaltig
export-two-columns = Zweispaltig
export-too-large = ein Bild mit {$w} × {$h} Pixeln ist zu groß
