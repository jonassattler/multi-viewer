analysis-stacked = Untereinander, gemeinsames X
    .hint = Eine X-Skala, gemeinsam gezoomt und verschoben
analysis-stacked-own-x = Untereinander, eigenes X
    .hint = Jedes hat seine eigene X-Skala und wird einzeln gezoomt
analysis-beside = Nebeneinander, eigenes X
    .hint = Höhen sind direkt vergleichbar, jedes hat seine eigene X-Skala
analysis-beside-common-x = Nebeneinander, gemeinsames X
    .hint = Überall die gleichen Skalen, gemeinsam gezoomt und verschoben
analysis-together = Ein Diagramm, gemeinsame Achsen
    .hint = Alle Linien verwenden die gleichen Skalen
analysis-together-own-y = Ein Diagramm, eigenes Y
    .hint = Jede Linie hat ihre eigene Y-Skala
analysis-together-own-x = Ein Diagramm, eigenes X
    .hint = Jede Linie hat ihre eigene X-Skala
analysis-together-own-xy = Ein Diagramm, eigenes X und Y
    .hint = Jede Linie füllt das gesamte Diagramm
analysis-axes-common-x = Gemeinsame X-Achse
analysis-axes-own-x = Eigene X-Achsen
analysis-axes-common-y-own-x = Gemeinsame Y-Achse, eigene X-Achsen
analysis-axes-common = Gemeinsame X- und Y-Achsen
analysis-axes-common-x-own-y = Gemeinsame X-Achse, eigene Y-Achsen
analysis-axes-own = Eigene X- und Y-Achsen
analysis-lines-only = Nur für Linien: Heatmaps würden sich gegenseitig verdecken
analysis-same-unit-only = Nur Werte gleicher Einheit können eine gemeinsame Y-Achse haben
analysis-numbers-x = Gleiche Zahlen entlang X, obwohl die Einheiten unterschiedlich sind
analysis-numbers-y = Gleiche Zahlen entlang Y, obwohl die Einheiten unterschiedlich sind
analysis-arrange =
    .hint =
        Anordnung der Diagramme dieser Gruppe.
        {$part}: {$name}. {$what}
analysis-part-stacked = Untereinander
analysis-part-beside = Nebeneinander
analysis-part-together = In einem Diagramm
analysis-own-axes = Eine Achse in der Farbe eines Diagramms gehört nur zu diesem, eine graue zu allen
analysis-all-plots = Neben allen Diagrammen
analysis-plot-here = Hier darstellen
analysis-all-tables = Neben allen Tabellen
analysis-into-table = In diese Tabelle
analysis-put-here = Hier ablegen
analysis-split = Teilen
analysis-divider =
    .hint = Ziehen, um den { $holds ->
            [plots] Diagrammen
           *[tables] Tabellen
        } auf einer Seite mehr Platz zu geben
analysis-refused-same = Befindet sich bereits dort
analysis-refused-there = Diese Registerkarte enthält es bereits
analysis-refused-deep = Eine Teilung ist nur vierfach verschachtelt möglich
analysis-refused-kpis = Die KPIs stimmen nicht überein
analysis-refused-many = Eine Registerkarte fasst {$most} { $holds ->
            [plots] Diagramme
           *[tables] Tabellen
        }
analysis-refused-small = Dort ist kein Platz für { $holds ->
            [plots] ein weiteres Diagramm
           *[tables] eine weitere Tabelle
        }
analysis-empty = Bewegen Sie den Mauszeiger links über eine Zeitreihe und fügen Sie eine abgeleitete Analyse hinzu, haken Sie eine vorhandene an oder ziehen Sie sie hierher
analysis-tabs-right = Weitere Registerkarten rechts
analysis-tabs-left = Weitere Registerkarten links
analysis-tab-new = Neue Registerkarte
analysis-tab-rename = Umbenennen
analysis-tab-close = Registerkarte schließen
    .hint = Die Registerkarte schließen und ihre { $holds ->
            [plots] Diagramme
           *[tables] Tabellen
        } entfernen
analysis-tab-name = Name
analysis-copy-tab =
    .hint = Alle Diagramme dieser Registerkarte als ein Bild kopieren
analysis-export-tab =
    .hint = Vorher Größe, Titel, Legende und Design festlegen
analysis-export =
    .hint = Die Diagramme dieser Registerkarte als ein Bild kopieren oder speichern
analysis-multi =
    .hint = Ein Cursor in jedem Diagramm über demselben X wie das unter dem Mauszeiger
analysis-linked = Gekoppelter Zoom
    .hint = Diagramme über demselben X werden gemeinsam gezoomt und verschoben
analysis-equalize =
    .hint = Angleichen: Nebeneinanderliegenden Diagrammen gleich viel Platz geben
analysis-fit =
    .hint = Einpassen: in jedem Diagramm alles anzeigen, wie ein Doppelklick
analysis-tab-plots =
        { $n ->
            [one] 1 Diagramm
           *[other] {$n} Diagramme
        }
analysis-tab-tables =
        { $n ->
            [one] 1 Tabelle
           *[other] {$n} Tabellen
        }
analysis-tab-empty = Noch nichts enthalten
analysis-tab =
    .hint = {$has}. Doppelklick zum Umbenennen, Ziehen zum Verschieben; { $holds ->
            [plots] Diagramme
           *[tables] Tabellen
        } können darauf abgelegt werden
