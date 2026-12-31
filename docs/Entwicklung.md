# Entwicklung

## Bauen und testen

Nötig ist nur Rust (aktuelle stabile Version).

```powershell
cargo run --release
cargo test --release
```

Die Tests laufen auch auf GitHub, bei jeder Änderung auf `main` und vor jedem Release. Sie kommen ohne
Spieldaten aus. In das Repository gehören keine Dateien aus Spielen.

Ändern sich Abhängigkeiten, muss die Liste ihrer Lizenzen neu geschrieben werden, der Viewer zeigt sie an:

```powershell
cmd /c "cargo run --bin probe -- licenses > THIRD-PARTY.txt"
```

## Aufbau

- `src/gb`: Game Boy mit Prozessor, Soundchip, Bildern und Karten
- `src/gba`: Game Boy Advance mit Grafiktabellen, Karten, Texten und Klangtechnik
- `src/nds`: ROM-Dateisystem, Nitro-Formate, SDAT, Namen und Kategorien je Generation
- `src/nds/world.rs`, `src/nds/world4.rs`: Karten der fünften und der vierten Generation
- `src/nds/data`: Spieldaten der DS-Spiele, `commands` enthält die Skriptbefehle je Spielpaar
- `src/topview.rs`: Draufsicht auf Karten ohne Grafikkarte
- `src/n3ds/alola.rs`, `src/n3ds/alola_world.rs`: Katalog und Weltansicht von Sonne, Mond, Ultrasonne und Ultramond, `gf.rs` liest ihre Modelle
- `src/n3ds`: CIA und RomFS, GARC, BCH, Texture Combiner, Bewegungen, Sound
- `src/n3ds/data`: Spieldaten der 3DS-Spiele, `layout.rs` enthält Raster und Kollision der Karten
- `src/cast.rs`: Namen der Charaktere
- `src/sorting.rs`: Kategorien nach Namen, für Sounds, Attacken und unbekannte Spiele
- `src/switch`: TRPFS-Archive, Trinity-Formate, BNTX, Wwise, Kollision
- `src/switch/data`: Spieldaten von Karmesin, Purpur, beiden Legenden, Schwert, Schild und Let's Go
- `src/lua`: liest übersetzte Lua-Skripte und macht daraus lesbare Schritte
- `src/pawn.rs`: dasselbe für die Pawn-Skripte aus Schwert, Schild, Let's Go und der 3DS-Spiele
- `src/gfpak`: Let's Go und Schwert/Schild mit GFPAK-Archiven, Modellen und Animationen
- `src/unity`: Strahlender Diamant mit Asset-Bundles, Modellen, Animationen und Bildern, `world.rs` setzt die Karten zusammen
- `src/unity/data`: Spieldaten von Strahlender Diamant, `src/unity/metadata.rs` liest die Namen aus dem Programm
- `src/katana`: Pokopia mit Archiv, Objektdatenbanken, Texttabellen, G1M, G1T, Animationen und Sounds, `plans.rs` und `world.rs` für die Kartenstücke
- `src/katana/data`: Spieldaten von Pokopia, `texts.rs` und `tables.rs` finden die Dateien ohne Namen
- `src/gamedata.rs`: Spieldaten aller Spiele in einer gemeinsamen Form
- `src/games.rs`: erkennt Spiele an ihren Kopfdaten, für die Startseite
- `src/folders.rs`: Ordner für Spiele und Exporte, Einstellungen
- `src/naming.rs`: Namen und feste Plätze aller exportierten Dateien
- `src/english.rs`, `src/english.txt`: englische Namen dafür. Eine neue Beschriftung oder Gruppe braucht dort eine Zeile,
  sonst heißt die Datei deutsch. `probe places <Spiel>` zeigt alle Namen eines Spiels
- `src/mcp.rs`, `src/mcp/tools.rs`: Zugang für KI-Agenten
- `src/icon.rs`, `build.rs`: Pokéball als Symbol des Programms und der Exe
- `src/update.rs`: Suche nach neuen Versionen und Austausch der Exe
- `src/masters`: Download des Modellpakets von MEGA, PMX-Modelle
- `src/scene.rs`, `src/render.rs`: gemeinsames Modell und Renderer
- `src/world.rs`, `src/render/world.rs`: zusammengesetzte Karten und ihre Darstellung
- `src/seam.rs`: Nähte zwischen überlappenden Karten
- `src/export.rs`, `src/batch.rs`: GLB-Export, einzeln und gesammelt
- `src/export/world.rs`: GLB-Export ganzer Karten
- `src/ui`, `src/app.rs`: Oberfläche
- `src/bin/probe.rs`: Kommandozeilenwerkzeug zum Untersuchen und Testen

Die Beschreibung des PtADPCM-Formats stammt aus dem Projekt
[vgmstream](https://github.com/vgmstream/vgmstream).
Der Aufbau der BCH- und Bewegungsdateien folgt dem gemeinfreien Projekt
[SPICA](https://github.com/gdkchan/SPICA). Wo die Tabellen der 3DS-Spiele liegen und wie ihre Einträge aufgebaut sind,
beschreibt das Projekt [pk3DS](https://github.com/kwsch/pk3DS), Code wurde daraus nicht übernommen.
## Neue Version veröffentlichen

Jeder gepushte Tag baut die Exe auf GitHub und legt ein Release mit ihr an. Die
Nachricht des Tags wird zum Text des Releases und erscheint im Viewer als Neuerungen.
Vorher die Version in `Cargo.toml` anpassen: Weicht sie vom Tag ab, bricht der Build
ab, denn der Viewer erkennt Updates am Vergleich der beiden. Vorabversionen wie
`0.6.0-beta` bietet er nicht an.

```powershell
git tag -a 0.6.0 -m "Was ist neu"
git push origin 0.6.0
```
