map-others-same = Alle Zeitachsen der Datei mit derselben Position. Die Position wird zwischen den Zeitpunkten, zu denen sie vorliegt, interpoliert; Zeitachsen mit eigenen Kanälen dieser Namen erhalten diese.
map-others-without = Alle Zeitachsen der Datei, die noch keine Position haben. Die Position wird zwischen den Zeitpunkten, zu denen sie vorliegt, interpoliert; Zeitachsen mit eigenen Kanälen dieser Namen erhalten diese.
map-set-position = Position festlegen
map-remove-position =
    .hint = Angeben, dass die Aufzeichnungsorte nicht bekannt sind
map-kind-geo = Längen- und Breitengrad
    .hint = Grad auf der Erde
map-kind-plane = X und Y
    .hint = Ein Weg: Abstand von einem Ausgangspunkt in beide Richtungen
map-add-channel-geo = Einen weiteren Kanal hinzufügen. Die Werte werden addiert, zum Beispiel ganze Grad in einem und der Rest in einem anderen Kanal
map-add-channel-plane = Einen weiteren Kanal hinzufügen. Die Werte werden in Metern addiert, unabhängig von der jeweiligen Einheit
map-leave-out = Diesen Kanal weglassen
map-pick-channel = Kanal auswählen
map-search-channels = Kanäle suchen
map-no-channel = Kein Kanal heißt so
map-position-bad = Die Position kann nicht verwendet werden
map-position-none = Keine Position
map-which = Welche Kanäle enthalten die Position?
map-more-to-come = {$n} weitere folgen
map-others = Auch für { $n ->
            [one] 1 weitere Zeitachse
           *[other] {$n} weitere Zeitachsen
        } der Datei
map-channel-with = Der Kanal mit { $axis ->
            [lon] dem Längengrad
            [lat] dem Breitengrad
            [x] X
           *[y] Y
        }
map-not-drawn-one = {$it} aus {$file} wird nicht dargestellt.
map-not-drawn-many = {$it} aus {$file} werden nicht dargestellt.
map-name = Karte
map-file-gone = {$name}: Die Datei ist nicht mehr vorhanden
map-zoom-in = Zum Anzeigen von {$name} hineinzoomen
map-no-closer = {$name} enthält hierfür keine höhere Auflösung
map-nothing-here = {$name} enthält hier nichts
map-divider =
    .hint = Ziehen, um der Karte oder den Diagrammen mehr Platz zu geben; Doppelklick: zurücksetzen
map-empty = Stellen Sie eine Zeitreihe dar oder ziehen Sie eine hierher, um zu sehen, wo sie aufgezeichnet wurde
map-no-room = Kein Platz für die Schieberegler von {$names}
map-fit =
    .hint = Alle Strecken vollständig anzeigen, wie ein Doppelklick auf die Karte
map-rotate-fit = Drehen & Einpassen
    .hint = Alle Strecken vollständig anzeigen, auf einer Karte, die für die größtmögliche Darstellung gedreht wird
map-on-picture = Im Bild
map-legend = Legende
    .hint = Welche Strecke welche ist und wofür die Farben der Zeitreihen stehen
map-plots = Diagramme
map-background = Hintergrundkarte
map-scale-rose = Maßstab und Windrose
map-copy = Karte kopieren
    .hint = Wie angezeigt kopieren
map-save = Karte speichern
map-export = Karte exportieren
map-export-button =
    .hint = Die Karte kopieren oder als Bild speichern, allein oder mit den Diagrammen darunter
map-path-fit-turned = Diese Strecke vollständig anzeigen, auf der Karte in ihrer aktuellen Drehung
map-path-fit = Diese Strecke vollständig anzeigen
map-path-rotate-fit = Die Karte so drehen, dass diese Strecke möglichst groß vollständig sichtbar ist
map-path-position = Position…
    .hint = Im Bereich rechts anzeigen und ändern, woraus sie gebildet wird
map-path-long = {$long} lang, {$n} Positionen
map-path-apart = im Abstand von {$apart} s, dazwischen geradlinig
map-tab-geo =
    .hint = Die Strecken aus Längen- und Breitengrad
map-tab-plane =
    .hint = Die Strecken aus X und Y
map-never-moved =
        {$path}
        Es gab keine Bewegung
map-slider =
    .hint =
        {$path}
        Ziehen Sie das Fenster, um es zu verschieben, und seine Ränder, um es zu vergrößern oder zu verkleinern; Mausrad: Zoom; Doppelklick: alles anzeigen
map-slider-path = Welchen Abschnitt der Strecke {$path} die Diagramme zeigen.
map-slider-series = {$name} entlang der Strecke {$of}, und welchen Abschnitt die Diagramme zeigen.
map-path-menu =
    .hint = Die Farbe der Strecke {$path} und die Zeitreihen daneben
map-take-off = {$name} von der Karte entfernen
map-take-off-stays = {$name} von der Karte entfernen: Das Diagramm bleibt erhalten
map-chip =
    .hint =
        {$name}
        Klicken, um Details zu sehen; Rechtsklick für die Farbskala und zum Entfernen von der Karte
map-chip-drag =
    .hint =
        {$name}
        Klicken, um Details zu sehen, in den Diagrammbereich ziehen, um sie darzustellen; Rechtsklick für die Farbskala und zum Entfernen von der Karte
map-colors-viewer = Wie der Viewer
map-copying-part = Karte {$name} wird kopiert… {$part} %
map-reading = Karte {$name} wird gelesen…
map-deleting = Karten werden gelöscht…
map-failed-bug = unerwarteter Fehler (Programmfehler)
map-unread = Die Karten können nicht gelesen werden: {$e}
map-none = Keine Karte
map-pick =
    .hint = Die Karte unter den Strecken. Weitere fügen Sie unter Optionen › Karteneinstellungen hinzu
map-dialog = Karteneinstellungen…
map-page-maps = Karten
map-page-settings = Darstellung
map-merge = Mehrfach befahrene Straßen zusammenfassen
map-merge-about = Hin- und Rückweg sind dann eine Linie, mit den Zeitreihen jeder Richtung auf ihrer eigenen Seite, ebenso Runden und andere Strecken auf derselben Straße. Das geschieht nur, solange die Karte so weit verkleinert ist, dass sich die Linien kaum unterscheiden lassen: Keine wird mehr als 3 Punkte neben ihrer Aufzeichnung gezeichnet. Ausgeschaltet liegt jede Linie immer genau dort, wo sie aufgezeichnet wurde.
map-on-top = Ausgewählten Zeitraum im Vordergrund zeichnen
map-on-top-about = Der Teil einer Strecke, den die Diagramme zeigen, liegt dann über dem gesamten Rest, auch wenn die Strecke später noch einmal dort entlangführt. Darunter bleibt die Reihenfolge erhalten: Was nach diesem Zeitraum kam, liegt über dem, was davor war. Ausgeschaltet wird alles in der Reihenfolge der Fahrt gezeichnet, und Späteres kann den ausgewählten Zeitraum verdecken. Zeigen die Diagramme alles, macht es keinen Unterschied.
map-about = Der Hintergrund für Strecken in Grad: MBTiles-Dateien, die Sie bereitstellen, mit Bildern oder mit Vektorkacheln im Shortbread-Schema. Aus dem Netzwerk wird nichts geladen.
map-vector-colors = Farben von Vektorkarten
    .hint = Worin eine Karte aus Vektorkacheln gezeichnet wird. Karten aus Bildern haben eigene Farben
map-add-copy = Kopie hinzufügen…
    .hint = Eine Karte in den Ordner des Viewers kopieren: Die Datei kann danach entfernt werden
map-add-link = Am Ort verwenden…
    .hint = Eine Karte an ihrem Ort verwenden, wenn sie zu groß ist, um doppelt vorzuliegen
map-looking = {$name} wird geprüft…
map-copying = {$name} wird kopiert: {$done} von {$of}
map-size-in = {$size} in {$folder}
map-open-folder = Ordner öffnen
map-clear = Alle löschen…
    .hint = Die Kopien aller Karten löschen und die am Ort verwendeten aus der Liste entfernen
map-use =
    .hint = Die Strecken über dieser Karte zeichnen
map-delete-copy = Diese Kopie löschen…
map-forget = Aus der Liste entfernen; die Datei bleibt erhalten
map-not-there = Die Datei ist nicht vorhanden: {$path}
map-in-place = Am Ort: {$path}
map-vector = Vektorkacheln
map-pictures = {$format}-Bilder
map-zoom = Zoom {$most}
map-zooms = Zoom {$least} bis {$most}
map-from-to = {$from} bis {$to}
map-delete-one = Kopie von {$name} löschen ({$size})? Die ursprüngliche Datei bleibt unverändert.
map-delete-rest = Übrige Kartendaten löschen ({$size}) und die Liste leeren? Die ursprünglichen Dateien bleiben unverändert, ebenso die am Ort verwendeten.
map-delete = Löschen
map-delete-all =
        { $n ->
            [one] Die Kopie von 1 Karte
           *[other] Die Kopien von {$n} Karten
        } löschen ({$size}) und die Liste leeren? Die ursprünglichen Dateien bleiben unverändert, ebenso die am Ort verwendeten.
map-longitude = Längengrad
map-latitude = Breitengrad
map-no-position = keine Position vorhanden. Legen Sie auf der Karte oder unter "Probleme" eine fest
map-channel-gone = ein Kanal der Position ist nicht mehr vorhanden
map-path-bug = die Strecke konnte nicht erstellt werden (Programmfehler)
map-no-places = keiner der Abtastwerte ist ein Ort: Ein Breitengrad liegt innerhalb von 90 Grad, ein Längengrad innerhalb von 360
map-no-pairs = zu keinem Zeitpunkt liegen sowohl X als auch Y vor
map-no-numbers = {$name} enthält keine Zahlen
map-other-times = {$name} hat andere Zeiten als der Kanal, zu dem es addiert wird
map-axis-empty = für einen Teil der Position ist kein Kanal angegeben
map-no-angle = {$name} hat die Einheit {$unit}, was kein Winkel ist
map-no-length = {$name} hat die Einheit {$unit}, was keine Länge ist
map-path-color = Streckenfarbe
map-add-series = Zeitreihe hinzufügen
map-on-the-map = Auf der Karte
map-off-stays = Das Diagramm bleibt erhalten und behält diese Farben, bis die Diagrammeinstellungen etwas anderes festlegen
map-off-gone = Sie ist nicht als Diagramm dargestellt und danach nirgends mehr zu sehen
map-color-taken =
    .hint = Eine andere Strecke mit dieser Farbe erhält die bisherige Farbe dieser Strecke
map-search-series = Zeitreihen suchen
map-all-on-map = Alle Zeitreihen dieser Strecke sind auf der Karte
map-no-series = Keine Zeitreihe heißt so
map-in-plots = In den Diagrammen
map-others-heading = Weitere
map-picture-slow = das Lesen der Karte {$name} dauert zu lange
map-picture-failed = Karte {$name}: {$why}
map-more = +{$n} weitere
map-of = Karte von {$it}
map-turn = Die Karte so drehen, dass { $name ->
            [north] Norden
            [east] Osten
            [south] Süden
           *[west] Westen
        } oben ist; das Mausrad dreht sie schrittweise
map-rose-north = N
map-rose-east = O
map-rose-south = S
map-rose-west = W
