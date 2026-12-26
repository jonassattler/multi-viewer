# Peilboot: Bezeichnungen, Messlinie und Auswertung der Dateien, die mit PB_ beginnen

Gilt für alle Dateien `PB_<Datum>_<Linie>`.

## Kanäle

- `POS_N`, `POS_O`: Position, geografische Breite und Länge in Grad
- `FUEG`: Fahrt über Grund in Knoten
- `TL`: Tiefenlot, also der Abstand vom Schwinger bis zum Grund in Metern, gerechnet mit einer Schallgeschwindigkeit von 1500 m/s
- `C_W`: gemessene Schallgeschwindigkeit im Wasser in m/s
- `HUB`: Hub des Bootes durch die Wellen in Metern

## Von der Lotung zur Wassertiefe

`TL` ist nicht die Wassertiefe. Vor jeder Angabe einer Tiefe:

1. Werte unter 0,3 m sind verlorene Echos. Sie werden entfernt und nicht als Tiefe gewertet.
2. Mit der echten Schallgeschwindigkeit umrechnen: `TL` mal `C_W` geteilt durch 1500.
3. 0,60 m dazu, denn so tief sitzt der Schwinger unter Wasser.

## Gebiete

- Südlich von 53,5480° N ist das Hafenbecken. Es gehört nicht zur Messlinie und wird nie ausgewertet, auch wenn dort die flachsten Stellen sind.
- Von 53,5480° N bis 53,5600° N geht die Messlinie. Nur sie zählt.
- Zwischen 53,5520° N und 53,5540° N liegt die Baggergrube 2. Sie wurde ausgehoben, um das Nachsacken zu beobachten: Dort ist es gewollt etwa 9 m tief. Das ist kein Befund.
- Jede andere Stelle der Messlinie, an der es tiefer als 7 m ist, ist ein Kolk (Auskolkung) und wird mit ihrer geografischen Breite gemeldet.

## Wann eine Fahrt gilt

Auf der Messlinie muss `FUEG` zwischen 3 und 5 Knoten liegen. Wo das Boot schneller war, reißt das Echo ab und die Tiefen sind zu ungenau: Dieser Teil der Linie ist ungültig und muss neu gefahren werden. Der Rest der Linie bleibt gültig. Im Hafenbecken ist langsamer gefahren worden, das ist in Ordnung.

## Was in den Bericht kommt

- Tiefen in Metern mit zwei Nachkommastellen, Orte als geografische Breite mit vier Nachkommastellen
- Die flachste Stelle und die mittlere Tiefe der Messlinie, die Kolke und die ungültigen Teile der Linie
- Bei einem `HUB` von mehr als 0,5 m steht im Bericht, dass die See zu rau war
