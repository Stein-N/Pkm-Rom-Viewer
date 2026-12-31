# Neuerungen

## 1.1.1 (31. Dezember 2026)

**Behoben**

- „Ordner öffnen“ nach einem Export zeigte oft „Dokumente“ statt des Ordners mit den exportierten Dateien.

## 1.1.0 (31. Dezember 2026)

**Exporte heißen jetzt englisch und liegen immer am selben Platz**

- Exportierte Dateien, ihre Gruppen und der Ordner des Spiels haben englische Namen aus Kleinbuchstaben, Ziffern und
  Unterstrichen, zum Beispiel `pokemon_sword/models/pokemon/0001_bulbasaur.glb`. Im Viewer bleiben die Namen deutsch.
- Jede Datei hat einen festen Platz, egal ob einzeln oder gesammelt exportiert: `models`, `textures`, `sounds`,
  `maps`, `data` und `snapshots`, bei den ersten vier mit einem Ordner je Gruppe. Ein erneuter Export ersetzt die Datei
  vom letzten Mal, Ansichten bekommen eine Nummer.
- Der Ordner eines Spiels heißt nach seinem Titel statt nach der ROM-Datei. Verschiedene Fassungen eines Spiels teilen
  sich einen Ordner.
- Die Knoten in exportierten Karten heißen `Ground`, `Terrain` und `Objects` statt „Boden“, „Gelaende“ und „Objekte“.
- `assets.json` nennt zu jedem Bild und Sound mit `file` den Ort beim Export.
- Früher exportierte Dateien bleiben unter ihrem alten Namen liegen und werden nicht mehr ersetzt.

**Behoben**

- „Als GLB exportieren“ bei Karten und die Auswahl von Varianten und Jahreszeiten galten dem zuletzt angeklickten
  Eintrag, auch wenn der noch lud oder beschädigt war. Jetzt gelten sie dem, was zu sehen ist.
- Ein Export brach ab, was gerade geladen wurde.
- Einstellungen gehen nicht mehr verloren, wenn der Computer beim Speichern ausgeht.

## 1.0.0 (29. Dezember 2026)

**Mehr Spiele**

- Game Boy: Rot, Blau, Gelb, Gold, Silber und Kristall
- Game Boy Advance: Rubin, Saphir, Smaragd, Feuerrot und Blattgrün
- Nintendo DS: Diamant, Perl, Platin, HeartGold, SoulSilver, Schwarz 2 und Weiß 2
- Nintendo 3DS: X, Y, Sonne, Mond, Ultrasonne und Ultramond
- Switch: Let's Go Pikachu und Evoli, Schwert, Schild, Strahlender Diamant, Legenden: Arceus und Legenden: Z-A
- Switch 2: Pokopia

**Spieldaten**

- Neuer Reiter „Daten“ mit Pokémon, Attacken, Items, Trainern, Fundorten, Karten, Texten und Skripten, die
  aufeinander verweisen. Texte gibt es bei vielen Spielen in allen Sprachen.
- Export als JSON. Den Aufbau beschreibt [docs/Datenformat.md](docs/Datenformat.md).
- Skripte erscheinen als lesbare Schritte.

**Welten**

- Weltansichten von Diamant und Perl bis Pokopia, mit Innenräumen
- Personen, Warps, Schilder, Items und Kollision lassen sich einblenden, soweit das Spiel sie kennt. Ein Klick
  auf einen Warp führt zur Zielkarte.
- Karten als Bild von oben

**Außerdem**

- KI-Agenten können den Viewer über MCP benutzen.
- Eigene Klangerzeugung für Musik von Game Boy, Game Boy Advance und Nintendo DS
- Spiele öffnen sich deutlich schneller, Karmesin, Purpur und Legenden: Z-A vor allem ab dem zweiten Mal.
- Bricht der Viewer ab, sagt er warum und schreibt ein Fehlerprotokoll auf den eigenen Computer.
- Der Quelltext steht unter der MIT-Lizenz.

## 0.6.1

Testversion, um das Update im Programm auszuprobieren. Keine Änderungen außer der Versionsnummer.

## 0.6.0

- Updates im Programm: Gibt es eine neue Version, erscheint oben rechts ein Hinweis mit den Neuerungen. Geladen
  und installiert wird erst nach einem Klick.
- Schwarz und Weiß: Hinter Gebäuden und Objekten steht, was sie sind.

## 0.5.0

Erste veröffentlichte Version.

- Modelle, Texturen, Animationen und Sounds aus eigenen Dumps von DS-, 3DS- und Switch-Spielen ansehen
- Weltansicht für Schwarz und Weiß, Omega Rubin und Alpha Saphir, Karmesin und Purpur
- Export von Modellen und Karten als GLB, Texturen als PNG, Sounds als WAV
- Modelle aus Pokémon Masters EX auf Wunsch herunterladen
