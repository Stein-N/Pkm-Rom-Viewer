Setze die 3DS-Spiele im Rust-Projekt Pkm-Rom-Viewer fort. Das Projekt ist von einem anderen PC umgezogen, den alten Verlauf hast du nicht.

**Stand auf GitHub (Stein-N/Pkm-Rom-Viewer)**
- `main` (daf6022): Omega Rubin, Alpha Saphir, X und Y sind fertig und geprüft.
- `3ds-sonne-mond`: Sonne und Mond, angefangen. Baut, die Tests laufen. Modelle und Bewegungen werden gelesen, sind aber noch nicht in die Oberfläche eingebunden, und niemand hat ein Bild davon angesehen.
- `warp-bubble` (6abc115): Ziel eines Warps als Sprechblase, fertig, aber nicht auf main. Beim Merge gibt es einen Konflikt in `src/ui/world_marks.rs`.
- Lies zuerst `uebergabe/README.md` auf `3ds-sonne-mond`. Dort stehen Archive, Formate, nächste Schritte und Prüfskripte.

**Einrichten**
1. Sieh nach, ob Rust und Node da sind. Frag mich nach dem Ordner mit den ROMs, falls du ihn nicht findest (früher `E:\PkmViewer\Games` mit `gb`, `gba`, `nds`, `switch` und `3ds`). Die ROMs liegen nicht im Repository.
2. Bau main, lass die Tests laufen und lege mit `uebergabe/pruefung/snapshot.sh` einen Vergleichsstand aller Spiele von main an, die auf diesem PC liegen.

**Aufgaben, in dieser Reihenfolge**
0. Führe `warp-bubble` mit main zusammen. Löse den Konflikt so, dass Sprechblase und Begehbarkeit je Ort (`shown` in `FieldGrid`) beide funktionieren. Sieh es dir in Platin und in der Overworld von X an, dann auf main.
1. Sonne und Mond auf `3ds-sonne-mond`. Zuerst prüfen, dass X, Y, Omega Rubin und Alpha Saphir dort gleich sind wie auf main, denn `bch.rs` wurde umgebaut.
2. Ultrasonne und Ultramond.

**So arbeiten**
- Ein Sub-Agent „3DS“ setzt in einem eigenen Worktree um. Du setzt nichts Großes selbst um, sondern prüfst jede Gruppe und bringst sie erst danach auf main, immer nur eine Gruppe auf einmal. Danach neu bauen, testen und dem Agenten sagen, dass main weiter ist.
- Ist eine Gruppe fertig, meldet er sie und macht gleich weiter. Findest du Fehler, behebt er sie zuerst.
- Der Agent committet nur auf seinem Branch und pusht nicht. Vor jeder Meldung übernimmt er den neuesten Stand von main.
- Er ändert nichts in `src/switch`, `src/gfpak`, `src/unity` und `src/katana`. Gemeinsame Dateien (`src/gamedata`, `src/ui`, `src/world.rs`, `src/pawn.rs`, README) nur wo nötig, in kleinen Commits, ohne Bestehendes umzubauen.
- Jeder hat seinen eigenen Build-Ordner und beendet nur Programme, die er selbst gestartet hat. Exporte mehrerer Spiele nacheinander, nicht gleichzeitig.
- Jede abgeschlossene Änderung einzeln committen. Geprüfte Gruppen pushst du sofort auf main. Halbfertiges bleibt auf einem eigenen Branch.
- Frag mich zwischendurch nur, wenn etwas installiert werden muss oder die ROMs fehlen.

**Inhalt je Gruppe**
- Modelle, Texturen, Bewegungen und Sound; Tabellen; Karten; Dialoge in allen Sprachen, Deutsch zuerst; Skripte; Weltansicht; dazu die Fundorte der Formate kurz in der README.
- Gleiches Datenformat, Tab „Daten“, JSON-Export, MCP-Werkzeuge und Weltansicht wie bei den fertigen Spielen. Nur erweitern, wo ein Spiel mehr hat, bestehende Felder nicht ändern. Gleiche Dinge heißen überall gleich (Mega-Entwicklungen, Z-Attacken, Regionalformen).

**Regeln für die Daten**
- ROMs nur lesen, nichts daran ändern.
- Nichts entschlüsseln und keine Schlüssel ins Repository. Lässt sich eine Datei nicht lesen, überspringen und am Ende nennen.
- Keine Spieldaten im Repository, Tests nur mit erfundenen Daten.
- Texte so lassen, wie sie im Spiel stehen.
- Dateien über Namen oder Inhalt finden statt über feste Nummern. In Ultrasonne liegen die Charaktere in anderen Archiven als in Sonne.

**Prüfen, erst der Agent, dann du in Stichproben**
- Jede Spalte gegen bekannte Werte, leere Felder gezählt und erklärt, Inselkönige, Top Vier und wilde Pokémon der ersten Gebiete.
- Verweise und Übergänge ohne tote Ziele, Positionen innerhalb der Karten und auf Bildern, `probe marks` für die Overworld.
- Screenshots der Weltansicht und Begehbarkeit; Bilder von Pokémon und Charakteren (Texturen, Augen, schillernde Farben, Bewegungen), auch aus mehreren Blickwinkeln; `probe opacity`; einige GLB-Dateien zurücklesen.
- Zwei Exporte sind gleich, jedes neue Feld und jeder neue Wert hat ein deutsches Wort, Vergleich der Editionen.
- Alle fertigen Spiele öffnen sich noch, und ihre Exporte sind unverändert.

**Zum Schluss**
- Den Ordner `uebergabe` löschen, bevor Sonne und Mond auf main kommen. Sichere die Notizen vorher für Ultrasonne und Ultramond außerhalb des Repositorys.
- Berichte mir nach jeder Gruppe und am Ende kurz auf Deutsch: was drin ist, was fehlt, was nicht geprüft wurde.

**Bekannte Lücken der fertigen 3DS-Spiele (nicht Teil des Auftrags)**
- Omega Rubin und Alpha Saphir: Wettbewerbe, Angebot an Dekorationen, Items beim DexNav, Orte von 31 Geschenken.
- X und Y: Wetter, Level und Chancen der Kontaktsafari, Beeren-Mutationen, Torhäuser in der Overworld. Neben Illumina City liegen noch wenige Marken ohne Boden (20 von 1600). Die Musik hat niemand angehört.
- Alle vier: Skriptfunktionen des Programms ohne Namen (`native_…`), Effekte im Format CGFX. clippy ist nie gelaufen.
