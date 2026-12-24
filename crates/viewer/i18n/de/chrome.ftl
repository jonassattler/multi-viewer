chrome-open = Öffnen…
    .hint = MDF-, RPC-III-, Parquet-, HDF5- oder CSV-Dateien öffnen (Strg+O)
chrome-window-restore = Wiederherstellen
chrome-window-maximize = Maximieren
chrome-window-minimize = Minimieren
chrome-recent = Zuletzt geöffnet
chrome-recent-none = Es wurden noch keine Dateien geöffnet
chrome-recent-clear = Liste leeren
    .hint = Diese Dateien nur hier vergessen; sie selbst bleiben erhalten
chrome-options = Optionen
chrome-theme = Design
chrome-align = Dateien nach Aufzeichnungsbeginn ausrichten
    .hint = Die Zeitreihen jeder Datei beginnen beim Aufzeichnungsbeginn der Datei relativ zur frühesten Datei, statt jede Datei bei 0
    .disabled = Benötigt mindestens zwei Dateien, deren Aufzeichnungsbeginn bekannt ist
chrome-plot-settings = Diagrammeinstellungen
    .hint = Wie Diagramme gezeichnet werden, was ihre Legenden enthalten und welche Farben sie haben
chrome-controls = Steuerung
    .hint = Was die Maus in einem Diagramm bewirkt, und die Tasten, die dazu gehalten werden
chrome-table-settings = Tabelleneinstellungen
    .hint = Wie die Tabellen der KPIs ihre Werte anzeigen
chrome-units = Einheiten
    .hint = Größen, die automatisch umgerechnet werden, und ihre Einheiten
chrome-maps = Karten
    .hint = Die Karten, die unter einer Strecke liegen können: hinzufügen und entfernen
chrome-post = Post Processing
    .hint = Das Python, das Ihre Post-Processing-Skripte ausführt, und deren Ordner
chrome-advanced = Erweitert
    .hint = Wie Kanäle in Ihren Dateien heißen, die eine Zeit oder eine Position enthalten
chrome-watermark = Wasserzeichen
    .hint = Ein Text oder ein Bild über der gesamten Anwendung, mit Linien darunter
chrome-watermark-show = Wasserzeichen anzeigen
chrome-load-dbc = DBC für alle Dateien laden…
    .hint = Die CAN-Frames aller geöffneten Dateien, die welche enthalten ({$can}), mit einer DBC-Datei dekodieren. Die DBC-Schaltfläche neben einer Datei in der Liste lädt eine DBC-Datei nur für diese Datei.
    .disabled = Keine geöffnete Datei enthält CAN-Frames
chrome-about = Über multi-viewer
    .hint = Die Version sowie die Lizenzen von multi-viewer und seinen Bestandteilen
chrome-status-found = {" "}{ $n ->
            [one] 1 Datensatz
           *[other] {$n} Datensätze
        } bisher
chrome-status-reading = {$files} wird gelesen…{$found}
chrome-status-reading-one = Zeitreihe wird gelesen…
chrome-status-reading-many = {$reading} Zeitreihen werden gelesen…
chrome-status-reading-any = Wird gelesen…
chrome-status-stop = Stopp
    .hint = Das laufende Post-Processing-Skript beenden
chrome-status-dismiss = Ausblenden
chrome-status =
    .hint = Gelesene Abtastwerte bleiben im Speicher, bis ihre Datei geschlossen wird
chrome-badge-other = sonstige
chrome-badge-not-open = noch nicht geöffnet
chrome-status-counts =
        { $files ->
            [one] 1 Datei
           *[other] {$files} Dateien
        } · {$shown} · {$cached} im Speicher
chrome-status-plotted = {$n} dargestellt
chrome-status-kpis =
        { $n ->
            [one] 1 KPI-Ergebnis
           *[other] {$n} KPI-Ergebnisse
        }
chrome-rail-info = Info: Details zur Auswahl
chrome-rail-chat = KI-Chat: Fragen zu den Daten stellen und den Viewer bedienen lassen
chrome-rail-close = Dieses Fenster schließen
chrome-rail-waits =
        {$hint}
        Wartet auf Sie
chrome-rail-works =
        {$hint}
        Ist beschäftigt
chrome-tab-time-series = Zeitreihen
    .hint = Die Diagramme
chrome-tab-map = Karte
    .hint = Die Diagramme und eine Karte der Aufzeichnungsorte
chrome-tab-analysis = Analyse
    .hint = Spektren, Histogramme und alles Weitere, was Skripte aus den Zeitreihen erstellen
chrome-tab-kpis = KPIs
    .hint = Tabellen und Diagramme der Kennzahlen, die Skripte berechnen
chrome-about-title = Über multi-viewer
chrome-about-copyright = Copyright © 2026, Jonas Sattler. Lizenziert unter der BSD-3-Clause-Lizenz.
chrome-about-licenses = Lizenzen von multi-viewer und seinen Bestandteilen
chrome-about-version = Version {$version}
chrome-notice-open = {$file} ist bereits geöffnet
chrome-notice-warnings = {$name}: mit { $warnings ->
            [one] 1 Warnung
           *[other] {$warnings} Warnungen
        } geöffnet
chrome-notice-unread = {$name}: { $n ->
            [one] 1 Zeitreihe konnte
           *[other] {$n} Zeitreihen konnten
        } nicht gelesen werden
chrome-notice-decoded = {$name}: {$signals} Signale aus {$messages} Botschaften und {$frames} Frames dekodiert
chrome-notice-watermark = Das Wasserzeichen kann nicht aus {$path} gelesen werden: {$why}
chrome-notice-not-open = die Datei ist nicht geöffnet
chrome-notice-dbc-everywhere = {$name}: ist bereits für alle Dateien mit CAN-Frames geladen
chrome-pick-open = Messdateien öffnen
chrome-pick-dbc = DBC laden
chrome-pick-dbc-all = DBC für alle Dateien laden
chrome-pick-python = Python-Interpreter
chrome-pick-environment = Ordner einer Python-Umgebung
chrome-pick-scripts = Ordner der Post-Processing-Skripte
chrome-pick-watermark = Bild des Wasserzeichens
chrome-pick-map-copy = Karte zum Kopieren
chrome-pick-map-use = Karte, die an ihrem Ort verwendet wird
chrome-file-bug = Fehler im Leseprogramm der Datei (Programmfehler)
chrome-filter-all = Alle Dateien
chrome-filter-data = Messdateien
chrome-filter-images = Bilder
chrome-filter-maps = Karten (MBTiles)
chrome-filter-programs = Programme
