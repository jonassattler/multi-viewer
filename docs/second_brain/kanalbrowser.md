# Kanalbrowser

Stand: 2027-01-01

Diese Datei hält die geltenden Anforderungen an die Kanalauswahl in multi-viewer. Bei späteren Planungen zuerst hier lesen.

## Bedienung

- Oben in der linken Spalte sitzt die Leiste der offenen Dateien. Darunter Suche, Liste oder Baum, Reiter, Gruppe, Farbe und Sortierung.
- Liste oder Baum. Zwischen Liste/Baum und dem Reiter sitzt ein quadratischer Button in Zeilenhöhe mit Carbon `collapse-all`. Ein Klick klappt alle Knoten zu, sodass nur die erste Ebene bleibt. In der Liste ist der Button deaktiviert.
- In der Liste ist alles offen: Dimensionsknoten, Dateien und MDF-Gruppen zeigen immer ihren Inhalt, haben keinen Klapp-Pfeil und klappen nicht per Doppelklick. **Aufklappen**, **Einklappen** und **Alle aufklappen** stehen im Kontextmenü deaktiviert. Der Klappzustand des Baums bleibt gespeichert und gilt wieder, sobald der Baum gezeigt wird.
- Liste oder Baum. Suche mit den Schaltern für Kanal, Einheit und Datei: Kurve, Lineal, Ordner. Die Schalter sind 80 % der Höhe des Suchfelds. Das × sitzt im Suchfeld und erscheint, sobald dort Text steht. Suchfeld, × und die Zeile darunter bleiben frei.
- Klick auf den gewählten Schalter für Kanal, Datei oder Einheit schaltet alle drei aus. Der Suchtext gilt dann für Kanal, Einheit und Datei. Ein anderer Schalter sucht weiter nur in diesem Feld.
- Die Vorschläge der Suche folgen dem Schalter: Serie und Alias bei Kanälen, Datei bei Dateien, Einheit bei Einheiten. Ist kein Schalter gewählt, wird der Text in Kanal, Einheit und Datei gesucht, und die Vorschläge zeigen alle drei Arten. Eine Datei aus den Vorschlägen begrenzt die Liste auf diese Datei.
- Reiter tragen den Titel im Dropdown, etwa `Reiter: keine`. Ein Klick auf den schon gewählten Reiter hebt die Reiterfilterung auf. Strg nimmt Reiter dazu oder heraus. **Alle** zeigt wieder alle Werte.
- Filterchips ohne ×. Ein Klick auf den Chip nimmt genau diesen Filter weg.
- **Filter zurücksetzen** erscheint, sobald ein Filter greift. Im Kontextmenü steht **Alle Filter aufheben**.
- Die Option **Nur dargestellte Zeitreihen** unter **Weitere Optionen** zeigt nur Kurven, die im offenen Tab geplottet sind.
- Farbe liegt nur hinter dem Text von Name und Einheit. Die Zeilenmarkierung eines gewählten Kanals bleibt daneben sichtbar.
- Datei, Dimension und Kanal rücken nach `depth` ein.
- Die linke Spalte bleibt ziehbar, höchstens zwei Drittel der Fensterbreite. Die Steuerung folgt der Spaltenbreite.
- Die Titel der Dropdowns Reiter, Gruppe, Farbe und Sortierung stehen fett.
- Sortierung: nach den Dimensionen stehen, durch eine Linie getrennt, **aufsteigend** und **absteigend**. Ohne Dimension bleibt die Dateireihenfolge.
- Keine Checkbox an der Zeile. Ein Zeichen zeigt, dass der Kanal im offenen Tab geplottet ist.
- Kanalwahl: Klick wählt einen, Strg schaltet um, Umschalt wählt den Bereich ab dem Anker, Strg+Umschalt legt den Bereich zur bisherigen Auswahl dazu.
- Doppelklick oder Enter stellt die Auswahl dar. Sind alle gewählten Kanäle schon geplottet, nimmt Enter sie wieder heraus. Solange die Suche die Tasten hat, gilt Enter der Suche.
- Klick auf einen Gruppenknoten markiert nur diesen Knoten, auch Datei und Einheit. Gleichnamige Knoten unter einem anderen Elternknoten bleiben unmarkiert. Ein Dateiklick zeigt die Datei weiter im rechten Panel.
- Kontextmenü auf Dimensionsknoten, Datei- und MDF-Gruppen: **Aufklappen** öffnet nur diesen Knoten, **Einklappen** schließt nur diesen Knoten, **Alle aufklappen** öffnet den Knoten und alle Kindgruppen. **Alle auswählen** wählt alle Blätter unterhalb dieses Knotens. Mit Strg kommen sie zur bestehenden Auswahl dazu.
- Auf einem Kanal stehen im Kontextmenü außerdem **Ausblenden** und **Exklusiv**.
- Im Kontextmenü liegt **Darstellen** als Untermenü: **alles in eigene Achsen**, **alles in eine Achse**, **jede Einheit in eine Achse**, **jeder Kanalname in eine Achse**, **Gleicher Rohname in allen Dateien**. Auf einem Knoten stellt das die Kanäle unter diesem Knoten dar, ohne dass sie zuvor gewählt sein müssen. **jede Einheit in eine Achse** und **jeder Kanalname in eine Achse** legen je ein Diagramm mit gemeinsamer Y-Achse an. Die Filter `Datei =`, `Datei ≠`, `Kanal =`, `Kanal ≠`, `Einheit =`, `Einheit ≠` liegen in einem Untermenü.
- Ziehen einer markierten Zeile nimmt die ganze Markierung mit, auch in die Analyse und zu den KPIs.
- Gewählte Kanäle der Übersicht liegen in den Diagrammen vorn, mit einem dünnen Saum in einem hellen Ton der Linienfarbe. Der Saum liegt auch um die Marker, etwas größer als die Marker selbst. Bei gefalteter Sicht liegt der Saum an den Peaks und dezent an den Rändern der Hülle. Die Einfügereihenfolge der Samples und Liniennummern bleibt die des Plots. Die Linienbreite bleibt, damit gefaltete Kurven nicht zu breiteren Pixelbalken werden.
- Ein Klick auf eine Kurve im Diagramm wählt denselben Kanal in der Übersicht und holt die Kurve nach vorn. Abwählen stellt die Plotreihenfolge wieder her. Highlight und Abwählen halten die Geometrie der übrigen Kurven. Ein weiterer Kanal kommt dazu; unveränderte Linien behalten ihre Folds.
- Messung Release, zwei Linien à 4·10⁶ Samples: erste Szene 9,5 ms, Highlight 2,4 ms mit unverändertem Stempel der anderen Linie, Abwählen 1,4 ms, Szene nach Hinzufügen 5,9 ms. Das Malen der gehaltenen Meshes ist danach nicht der Engpass; eine 2-Layer-Technik bleibt deshalb weg.
- Eine gefaltete Linie unter zwei Gerätepixeln bleibt eine Spalte breit. Erst ab zwei Pixeln nimmt plotcore Nachbarspalten dazu, sonst wirkten die Balken nur verbreitert.
- Die Kanalliste kommt aus dem Header, ohne die Samples zu lesen. Eine Datei ist bereit, sobald der Header da ist. Auch große RSP-Dateien zeigen die Kanäle in wenigen Millisekunden.
- Jede Datei ist ein eigener Knoten, auch wenn zwei gleich heißen. Die Knoten gehen nach der Datei-ID; der Name ist nur Anzeige, `%` oder `/` darin stören nicht. Farbe, Reiter und der Filter `Datei =` gehen weiter nach dem Namen.
- Auf- und Zuklappen bleibt erhalten, wenn weitere Dateien geladen werden. Neue Knoten öffnen sich einmal von selbst, wenn sie wenig zeigen; was der Nutzer schließt, bleibt zu, auch während einer Suche.
- Darstellen und Enter folgen der Reihenfolge der Liste. **Alle auswählen** und **Darstellen** eines Knotens nehmen nur darstellbare Kanäle, keine Zeitkanäle.
- Ab mehr als 100 Zeitreihen fragt jedes Darstellen zuerst, auch **alles in eine Achse**, **jede Einheit in eine Achse** und **jeder Kanalname in eine Achse**.
- Enter stellt nichts dar, solange ein Dialog oder Menü offen ist oder ein Feld den Fokus hat.
- Skriptergebnisse stehen unter ihrer Quelle, auch ohne Dateigruppierung: Ergebnisse aus einer Datei oder Gruppe unter dem offenen Dateiknoten, ohne Dateigruppierung oben in der Liste; Ergebnisse von Ergebnissen jeweils darunter.
- Der Filter nach der physikalischen Größe liegt unter **Weitere Optionen**.
- Den umgekehrten Baum (Invert Tree) gibt es nicht mehr; die Gruppierung nach Kanal übernimmt seine Aufgabe.

## Blätter und Dateiname

- Unter den Gruppen stehen die wählbaren Einträge. Auswahl und Plot treffen weiter die Serie.
- Der Dateiname erscheint am Kanal nur, wenn er aus dem Kontext nicht schon hervorgeht. Bei nur einer geladenen Datei nicht.
- An Knoten der Kanalübersicht steht der Dateialias, kursiv, sobald einer gesetzt ist: Dateigruppe, verschachtelter Dateiknoten, Dateiblatt und der Anhang `· datei` am Kanal. Ohne Alias bleibt der Dateiname. Die Dateileiste, Legenden und der Alias-Dialog behalten `Alias • Name`. Gruppierung, Filter `Datei = …` und die Farbe nach Datei bleiben am echten Dateinamen.
- Die Dateisuche trifft den Dateinamen. Mit **Auch Aliasse durchsuchen** trifft sie zusätzlich den Dateialias.
- Ohne Datei in Gruppe oder Reiter und mit zwei Dateien trägt ein gleicher Kanalname den Dateinamen oder den Dateialias: `time · runs.h5`.
- **Kanal/Datei:** Kanal ist der Gruppenknoten, Datei ist das Blatt. Keine dritte Kanalebene.

```
column
  runs.h5
  runs_latest.h5
```

- Datei/Einheit bleibt Datei, darunter Einheit, darunter das Kanalblatt.
- **Einheit/Kanal:** Einheit ist der Gruppenknoten, der Kanal ist das Blatt. Unter `%` steht `__CFPW` und, wenn die Datei nicht schon aus der Struktur folgt, der Dateiname. Kein Zwischenknoten `__CFPW`.
- Ist die letzte Gruppendimension Kanal und steht schon eine Gruppe darüber, ist der Kanal das Blatt.
- Einheiten bleiben in der Schreibweise der Datei: `m/s²`, nicht `m/s2`. `1/min` ist ein Knoten, kein geteilter Pfad.
- Der Standardbaum ohne eigene Gruppe bleibt nach Datei gruppiert; darunter stehen die Kanäle.

## Zeitschriebe

- Mausrad auf der Plotfläche: ohne Strg und Umschalt zoomt es X; ist „Mausrad zoomt auch vertikal“ gewählt, auch Y. Strg und Umschalt überschreiben das: Ist nur eine der beiden Tasten gehalten, zoomt die Achse, der sie in den Einstellungen zugewiesen ist. Sind beide gehalten, zoomen immer beide Achsen.
- Auf der Y-Achse unter dem Zeiger: Linkszug verschiebt diese Achse, Rechtszug skaliert sie, das Rad verschiebt sie, Strg+Rad skaliert sie um die Maus. Rechtszug nach oben vergrößert die Darstellung (die Achse zeigt eine kleinere Spanne), nach unten verkleinert er sie. Das gilt für die gemeinsame Achse und für jede eigene Achse einer Kurve, in den Zeitschrieben und in der Analyse, auch nachdem im Plotbereich geschwenkt wurde. Bei mehreren eigenen Achsen bewegt sich nur die getroffene. X bleibt fest. Auf der Plotfläche gelten weiter die bisherigen Gesten.
- Mit gehaltener Alt-Taste nimmt ein Linkszug die Y-Achse auf, sobald das Diagramm mehr als eine Y-Achse hat. Beim Ziehen folgt der Glyph `Draggable`. Drop gilt nur auf eine andere Y-Achse desselben Diagramms, mit denselben Fünfteln: das innere 3/5 legt die Kurven dieser Achse auf die getroffene, das linke oder rechte Fünftel stellt die Achse links oder rechts daneben. Ohne Alt bleibt der Linkszug das Verschieben der Achse. Auf der Plotfläche bleibt Alt+Zug weiter Shift und Offset.
- Entscheidend ist der Druckpunkt: Ein Alt+Linkszug, der auf einer Y-Achse beginnt, gehört der Achse und verschiebt nie eine Kurve, auch nicht, wenn der Zeiger dabei in die Plotfläche kommt, und auch nicht bei nur einer Y-Achse (dann passiert nichts).
- Eine von Hand verschobene Kurve (Alt+Zug) behält ihre Linie: Je Frame wird nur die Linientransformation (`set_line_transform`) neu gesetzt, die Linie wird weder entfernt und neu gefaltet noch im Hintergrund neu gebaut.
- Der Zug auf der Y-Achse merkt sich den Druckpunkt, auch wenn die Szene erst im nächsten Frame da ist. Verschobene eigene Achsen bleiben über ein Neuzeichnen. Der Zug beginnt nur, wenn der Druckpunkt auf der Achse lag: ein Schwenk der Plotfläche, der über eine Achse fährt, bewegt sie nicht. Liegt ein Menü oder Dialog über der Achse, gehen die Gesten an diesen.
- Kommt ein langer Kanal in ein bestehendes Diagramm, faltet ihn ein Hintergrund-Thread; `amend` übernimmt nur, was in einen Frame passt (etwa 6 ms), und weiter das Entfernen von Kurven und die Achsenpflege.
- Shift, Offset und Scale einer Kurve setzt plotcore mit `setLineTransform`; das Achsenfenster bleibt. Dasselbe gilt für die Einheitenumrechnung.
- Liegt der Zeiger in einer gefalteten Füllung, trifft Hover und Klick die vordere Linie. Der Cursor sitzt auf der näheren Hüllkante und bleibt dort, solange der Zeiger in derselben Spalte derselben Linie bleibt. Außerhalb jeder Füllung gilt weiter das nächste Sample. Im Tooltip stehen nur Kurven, deren Sample an dieser Zeit nicht unter einer vorderen Füllung liegt. Das gilt für den einfachen Cursor und für Multi Cursor, in den Zeitschrieben und in der Analyse, auch bei Snap nach Zeit.
- Pillen und Kanäle aus der Übersicht fallen auf drei Zonen: die Y-Achse, die Plotfläche oder das Diagramm. Die kleinste getroffene Zone gewinnt; Achse und Plotfläche haben Vorrang vor dem Einfügen am Rand. Drop auf Diagramm oder Plotfläche fügt die Kurven dem Diagramm hinzu. Jede Y-Achse teilt sich in Fünftel: das innere 3/5 hebt die ganze Achse hervor und legt die Kurven auf diese Achse; das linke oder rechte Fünftel hebt nur dieses Feld hervor und erzeugt eine neue Achse links oder rechts neben der getroffenen. Alle Achsen stehen weiter links der Plotfläche. War nur eine Y-Achse da, wechselt der Modus auf mehrere Y-Achsen. Liegen danach alle Kurven auf einer Achse, wechselt der Modus auf gemeinsame Y-Achse. Eine Kurve, die schon im Diagramm liegt, wechselt beim Drop auf eine andere Achse dorthin. Ganze Plot-Pille, Gruppenchip und Mehrfachauswahl nehmen alle Kurven mit. In der Analyse gelten dieselben drei Zonen, sobald das Ziel ein Join wäre; Teilen neben einem Plot und der Seitenrand bleiben.
- Der Wechsel auf gemeinsame Y-Achse vergisst die Achsengruppen. plotcore zeichnet dann eine gemeinsame Achse, auch wenn zuvor eigene Achsen da waren.
- Der leere Plotbereich sagt: Doppelklicken Sie links eine Zeitreihe, um sie darzustellen, oder ziehen Sie sie hierher.
