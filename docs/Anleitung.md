# Anleitung

Was der Viewer kann und wie man ihn bedient. Was bei einzelnen Spielen anders ist, steht unter
[Hinweise zu den Spielen](Spiele.md).

## Startseite

Die Startseite zeigt alle Spiele mit Cover, nach Konsole getrennt und nach Erscheinungsjahr
sortiert. Oben lassen sie sich durchsuchen und auf eine Konsole eingrenzen. „Spiel öffnen“
nimmt auch Dateien und Ordner von anderen Orten. Ein Klick auf den Pokéball links oben führt
jederzeit zurück, das geöffnete Spiel bleibt dabei geladen. Ein Klick auf seinen Namen
daneben wechselt direkt zu einem anderen Spiel.

Unter „Einstellungen“ stehen der Speicherort, die Schriftgröße, der Download von Pokémon
Masters EX, die Verbindung für KI-Agenten und die Lizenzen.

## Ordner für Spiele und Exporte

Beim ersten Start fragt der Viewer nach einem Ort und legt dort diesen Ordner an:

```text
PkmViewer
├── Games
│   ├── gb        Game-Boy-ROMs
│   ├── gba       Game-Boy-Advance-ROMs
│   ├── nds       NDS-ROMs
│   ├── 3ds       entschlüsselte 3DS-ROMs
│   ├── switch    entpackte Switch-Spiele, ein Ordner je Spiel
│   └── mobile    Pokémon Masters EX (Download im Programm)
├── Export        ein Ordner je Spiel
└── Keyart        Bilder für die Startseite
```

- Spiele unter `Games` erscheinen auf der Startseite, neue sobald das Fenster wieder
  im Vordergrund ist. Andere Dateien lassen sich weiterhin über die Schaltflächen oder
  per Drag & Drop öffnen.
- **Keyarts:** Die Bilder der Switch-Spiele stammen aus dem Spiel selbst. Für NDS- und
  3DS-Spiele lädt der Viewer das Cover einmalig von [GameTDB](https://www.gametdb.com),
  für Game-Boy-Spiele von [libretro-thumbnails](https://github.com/libretro-thumbnails) und
  für Pokémon Masters EX das App-Icon aus dem App Store. Übertragen wird dabei nur der
  Produktcode des Spiels, etwa `IRBD`. Ohne Internet erscheint das kleine Icon aus der
  ROM. Für ein eigenes Bild die Datei in `Keyart` ersetzen. Fehlt einem entpackten
  Switch-Spiel der Ordner `control` und damit sein Bild, nimmt der Viewer von dort eine Datei
  mit der Titel-ID als Namen, für Legenden: Z-A etwa `0100F43008C44000.jpg`.
- Exporte landen ohne Rückfrage in `Export/<Spielname>`. Danach führt „Ordner öffnen“
  dorthin. Wo dort was liegt, steht unter [Namen der Exporte](#namen-der-exporte).
- Ein erneuter Export ersetzt die Datei vom letzten Mal, einzeln wie gesammelt. Alle anderen
  Dateien bleiben. Eigene Änderungen an exportierten Dateien deshalb unter anderem Namen
  speichern. Nur Ansichten („Als PNG“) ersetzen nichts, sie bekommen eine Nummer.
- „Speicherort ändern …“ unter „Einstellungen“ legt den Ordner an einem anderen Ort an.
  Vorhandene Dateien verschiebt der Viewer nicht.
- Der gewählte Ort und die Schriftgröße stehen in `PkmViewer/settings.json` im Benutzerprofil, unter Windows
  in `%APPDATA%`. Daneben liegt nach einem Fehler `Fehler.txt`.
- Was der Viewer über Karmesin, Purpur und Legenden: Z-A herausgefunden hat, merkt er sich unter Windows in
  `%LOCALAPPDATA%\PkmViewer\Cache`. Der Ordner lässt sich jederzeit löschen, das nächste Öffnen dauert dann einmal länger.

### Namen der Exporte

Jede Datei hat einen festen Platz, egal ob einzeln, gesammelt oder von einem KI-Agenten exportiert:

```text
Export/pokemon_platinum_version
├── models/<gruppe>/<name>.glb
│   └── <name>/<textur>.png             einzeln gespeicherte Texturen eines Modells
├── textures/<gruppe>/<name>.png
├── sounds/<gruppe>/<name>.wav
├── maps/<gruppe>/<name>.glb
│   └── <name>/tile_08_05_<ort>.glb     offene Welten in Kacheln
├── data/pokemon.json …
└── snapshots/<name>.png                Ansichten
```

- Der Ordner heißt nach dem englischen Titel des Spiels, nicht nach der ROM-Datei. Verschiedene
  Fassungen eines Spiels, etwa deutsch und englisch oder eine veränderte ROM, teilen sich
  deshalb einen Ordner und ersetzen dort gegenseitig ihre Dateien. Kennt der Viewer das Spiel
  nicht, zählt der Name der Datei.
- Alle Namen sind englisch, auch bei deutschen Spielen: „0001 Bisasam“ wird zu `0001_bulbasaur`.
  Im Viewer bleiben sie deutsch. Interne Namen der Entwickler bleiben, wie sie sind, ebenso einzelne Namen, zu denen
  der Viewer keine Übersetzung kennt.
- Namen bestehen nur aus Kleinbuchstaben, Ziffern und Unterstrichen: „029 Nidoran♀ – vorne“
  wird zu `029_nidoran_f_front`, „Städte & Routen“ zu `towns_and_routes`. Schriftzeichen
  anderer Sprachen entfallen.
- Hießen zwei Dateien gleich, bekommt die zweite eine Nummer: `tv.glb`, `tv_2.glb`. Die Nummer
  hängt nicht davon ab, was gerade ausgewählt ist.
- Varianten und Jahreszeiten stehen am Ende: `whole_overworld_277_parts_winter.glb`.
- Die Dateien der Karten in `data/maps` heißen weiterhin wie ihre ID, zum Beispiel `24.4.json`.

## Bedienung

| Aktion | Eingabe |
| --- | --- |
| Drehen | Ziehen mit der linken Maustaste |
| Verschieben | Rechte Maustaste oder Umschalt + Ziehen |
| Zoomen | Mausrad |
| Zentrieren | Doppelklick |
| Abspielen, anhalten | Leertaste |
| Nächstes, voriges Element | Pfeiltasten |

Bei NDS-Modellen lassen sich mehrere Animationsarten gleichzeitig aktivieren,
zum Beispiel Skelett und Textur-UV. Ansichten und Texturen lassen sich als PNG
speichern, Sounds als WAV.

## Texturen

Der Reiter „Texturen“ ist nach Verwendung sortiert, zum Beispiel Items, Trainer,
Pokémon-Icons, „Overlay · Kampf“, „Overlay · Menüs“ oder Effekte. Die Suche findet
auch deutsche Namen von Items, Attacken und Pokémon, soweit das Spiel sie einer
Grafik zuordnet.

- Schwarz/Weiß: Menüs und Sprites erscheinen fertig zusammengesetzt, die rohen
  Kacheln stehen am Ende. Welche Farben zu einer Menügrafik gehören, steht nur
  im Programm. Der Viewer schätzt das, einzelne Grafiken haben deshalb falsche
  Farben, etwa einige Bänder.
- Omega Rubin: Items, Pokémon-Icons, Pokémon-Bilder und Trainer tragen ihre
  deutschen Namen, Formen eingeschlossen. Die Trainer-Avatare haben nur Nummern.
  X und Y enthalten keine gezeichneten Bilder der Pokémon, nur Icons.
- Sonne, Mond, Ultrasonne und Ultramond: Items, Pokémon-Icons und Pokémon-Bilder tragen ihre deutschen Namen, auch schillernde
  und Alola-Formen.
- Karmesin: Normal-Maps erhalten ihren Blaukanal zurück, Lichtkarten werden so
  weit abgedunkelt, dass ihre Abstufungen sichtbar sind.
- Karmesin: Items ohne eigenes Bild stehen unter „Items · Nicht im Spiel“. Das
  graue Pokéball-Zeichen ist der Platzhalter des Spiels.
- Pokopia: Die Bilder der Items haben nur Nummern. Welches Item sie zeigen, steht im
  Reiter „Daten“ beim Item.
- Pokopia: „Karten · Draufsicht“ zeigt jedes Kartenstück von oben.
- „Geglättet“ schaltet zwischen weichen Übergängen und harten Pixeln um.
- Texturen ohne jede Deckkraft zeigt der Viewer deckend und weist darauf hin.

### Texturen exportieren

Das Kästchen vor einer Kategorie wählt alle ihre Texturen, einzelne lassen sich
wie bei den Modellen dazu- oder abwählen. „… Texturen exportieren“ unter der
Liste schreibt sie als PNG-Dateien nach `textures`, mit einem Ordner je Kategorie. Einträge mit mehr als zwei Bildern,
etwa Menüs oder Kartensätze, bekommen einen eigenen Ordner. Sounds lassen sich genauso
anhaken und als WAV-Dateien exportieren.

## Weltansicht

Der Reiter „Welt“ setzt bei Pokémon Diamant/Perl, Platin, HeartGold/SoulSilver, Schwarz/Weiß,
Schwarz 2/Weiß 2, X/Y, Omega Rubin/Alpha Saphir, Sonne/Mond und Ultrasonne/Ultramond die ganze Overworld aus ihren Kartenteilen
zusammen, mit Gebäuden, Türen und bewegtem Wasser, in Schwarz/Weiß auch mit den vier
Jahreszeiten. Höhlen und
Innenräume sind eigene Karten in derselben Liste. Bei Karmesin/Purpur zeigt er die
offenen Welten Paldea, Kitakami und Blaubeer-Terrarium und unter „Innenräume“ rund 90 Räume und
Höhlen. Von Legenden: Z-A zeigt er Illumina City mit 116 weiteren Gebieten und Räumen, von
Legenden: Arceus Jubeldorf, die fünf Gebiete der Hisui-Region und die Räume. Schwert und Schild haben
43 Gebiete im Freien, 147 Räume und 56 Kampfplätze, Let's Go Pikachu und Evoli 24 Gebiete und Höhlen und 120 Räume. Strahlender Diamant zeigt Sinnoh als Ganzes, das Großmoor, 247 Räume und Höhlen und 114 Räume des Untergrunds. Ein Klick auf einen Ort fliegt dorthin. Getestet mit
allen acht deutschen DS-Spielen außer Schwarz 2, mit Omega Rubin, mit X und mit Karmesin.

Bei den DS-Spielen blendet die zweite Reihe der Leiste oben rechts ein, was auf den Karten ist:
Auslöser, Warps, Schilder, versteckte Items, Personen und die Begehbarkeit jedes Feldes. Dafür
muss die Kamera nah genug sein. Ein Klick auf einen Warp zeigt Name und Bild der Zielkarte mit
einer Markierung am Ziel. Beides steht in einer Sprechblase, die am Warp hängt und sich mit der Karte bewegt.
„Zur Karte“ führt dorthin, auch in eine andere Karte der Liste, und
„Zurück“ wieder an die alte Stelle. Teilen sich mehrere Karten dieselben Räume, etwa die
Pokémon-Center, lässt sich in der Leiste wählen, wessen Personen und Warps erscheinen.

X, Y, Omega Rubin und Alpha Saphir haben dieselben Einblendungen, auch auf der zusammengesetzten Overworld. Personen erscheinen
dort als Punkt, ihr Modell steht unter „Charaktere“.

Sonne und Mond zeigen die Inseln Mele-Mele, Akala, Ula-Ula und Poni und 208 Räume, Höhlen und Sonderkarten, Ultrasonne und
Ultramond dieselben Inseln, Lili’i und Hauholi City für den Anfang des Spiels und 298 Räume, darunter die Ultradimension und das
Rocket-Schloss. Dort gibt es kein Raster mehr, alles steht frei in Metern. Die Kollision färbt grün, worauf man steht, und rot die Wände bis 2,5 Meter über dem Boden.

Die Spiele für die Switch haben dieselbe Reihe. Dazu kommen Items, wilde Pokémon mit festem Platz,
Raid-Kristalle, Flugpunkte und die Kollision: grün, worauf man steht, rot, woran man hängen bleibt.
Die Kollision liest der Viewer erst, wenn man sie einschaltet. Strahlender Diamant hat wie die DS-Spiele ein Raster, dort färbt „Begehbarkeit“ jedes Feld.

| Aktion | Eingabe |
| --- | --- |
| Über die Karte bewegen | Ziehen mit der linken Maustaste |
| Drehen und neigen | Rechte Maustaste oder Umschalt + Ziehen |
| Zoomen | Mausrad |
| Fliegen, schneller fliegen | W A S D, mit Umschalt |
| Tiefer, höher | Q, E |
| Übersicht | Doppelklick |

- Personen und Gegenstände, die das Spiel erst per Ereignis setzt, fehlen in den Modellen. Bei den
  DS-Spielen zeigen die Einblendungen alle Personen, auch die, die nie gleichzeitig da sind.
- Einblendungen liegen immer über den Modellen. In Schwarz bis Weiß 2 stehen einige Personen, Warps
  und Auslöser nicht im Raster, sondern auf Linien (Brücken, Stratos City). Sie erscheinen nur im
  Reiter „Daten“.
- Diamant bis SoulSilver: Gebäude stehen still, ihre Animationen (Türen, Windräder) spielt nur der
  Reiter „Modelle“ ab. In Platin sind fünf Karten, in HeartGold/SoulSilver vier nicht ganz mit
  Texturen versehen, darunter Teile der Zerrwelt. Die Texturen setzt dort vermutlich erst das Spiel.
- Schwarz/Weiß: Städte wie Stratos City sind im Spiel eigene Karten und stehen
  deshalb nicht auf der großen Karte. Die Lücken zwischen den Teilen gibt es auch
  im Spiel.
- Omega Rubin: Die Teilkarten des Spiels überlappen sich und passen nicht genau
  aneinander. Der Viewer dehnt sie leicht, damit die Wege aufeinandertreffen, und
  zeigt jede Fläche nur von der Karte, deren begehbarer Teil am nächsten liegt.
- Omega Rubin: Xeneroville, der begehbare Schlotberg und die Unterwassergebiete
  sind eigene Karten. Malvenfroh City zeigt seinen Dachgarten, die Hallen darunter
  sind als eigene Karten zu finden.
- X und Y: Zwischen den Teilkarten liegen Torhäuser, sie fehlen in der Overworld und hinterlassen Lücken.
  Cromlexia und Frescora erscheinen so, wie sie am Anfang des Spiels sind, ihre späteren Fassungen sind eigene
  Karten. Schwarze Flächen am Rand einer Karte gehören zur Kulisse.
- Sonne, Mond, Ultrasonne und Ultramond: Jedes Gebiet einer Insel bringt sein eigenes Land mit, dazu grob das seiner Nachbarn. Der Viewer schneidet das Land
  an der Grenze der Gebiete und zeigt dahinter das des Nachbarn. Was von keinem Weg aus zu sehen ist, gibt es im Spiel
  nicht: Im Inneren von Ula-Ula und Poni und an einigen Stellen im Meer bleiben Lücken. Weit draußen verblasst das Meer. Die Haina-Wüste, der Mount Lanakila und
  die Städte mit eigenem Eingang sind eigene Karten.
- „Kulisse“ blendet den gemalten Himmel und die Fernsicht ein.
- Karmesin: Paldea, Kitakami und das Blaubeer-Terrarium sind je eine große Karte.
  Paldea lädt etwa 10 Sekunden und braucht rund 2 GB Arbeitsspeicher.
- Karmesin: Zone Null steht nur mit einzelnen Räumen in der Liste. Einzelne Grashalme und Lichter
  fehlen. In Räumen lässt der Viewer Decken und Außenwände weg, damit man hineinsieht. Wasser ist einfarbig, weil das Spiel es aus Wellen und Tiefe
  berechnet. Ferne Bäume sind vereinfacht.
- Karmesin: Die Kamera folgt dem Gelände und taucht nicht in den Boden ein.
- Schwert/Schild und Let's Go: Jedes Gebiet ist eine eigene Karte, so wie das Spiel es lädt. Eine Karte der ganzen
  Region gibt es nicht. Wasser ist einfarbig, Lichtkegel und Schattenflächen fehlen. Kollisionswände sind im Spiel
  100 Meter hoch, der Viewer zeigt sie bis 2,5 Meter über dem Boden.
- Let's Go: Kanto besteht aus neun zusammenhängenden Gebieten, die im Spiel nur durch Torhäuser und Höhlen verbunden sind. Das hohe
  Gras verteilt erst das Spiel. Zu sehen sind nur die dunklen Bodenflächen, die Bereiche stehen unter „Wilde Pokémon“.
  Zu sehen ist der Stand am Anfang der Geschichte: Was das Skript für ein neues Spiel ausblendet, etwa heruntergefallene Felsen, fehlt.
  Wo die Editionen sich dabei unterscheiden, gilt Pikachu.
- Strahlender Diamant: Sinnoh ist aus 13 Gebieten zusammengesetzt, die das Spiel einzeln lädt. Jeder Ort kommt aus dem Gebiet, zu dem er
  gehört. Was dazwischen fehlt, baut auch das Spiel nicht, etwa das Innere des Kraterbergs. Wasser ist einfarbig, Nebel, Lichtkegel und
  Schatten an Eingängen fehlen. Der Weg zum Blumenparadies steht immer da, obwohl er im Spiel erst mit einem Ereignis erscheint. Schwarze Flächen am Rand von Räumen gehören zur Kulisse.
- Pokopia: Das Spiel speichert seine Welt in 792 Kartenstücken aus Blöcken und Gegenständen. Jedes ist eine eigene Karte, ein Block ist ein Meter.
  Wo die Stücke in der Welt liegen, haben wir nicht gefunden. Bei 19 Paaren und Gruppen setzen sich die Ränder Block für Block fort, sie stehen
  zusätzlich als „Zusammenhängende Kartenstücke“ in der Liste. Die Flächen der Blöcke kommen aus den Bildern ihrer Items, auf denen jeder Block als
  Würfel zu sehen ist. Blöcke ohne solches Bild sind grau, die meisten davon haben auch keinen Namen. Wasser und Lava sind einfarbig. Etwa jeder zwanzigste
  Gegenstand fehlt, weil sein Modell nicht zu finden war. Gegenstände mit gerader Breite sind um einen halben Block versetzt, das ist vermutet: So
  stecken die wenigsten in Wänden. Personen stehen dort, wo ein Skript sie hinstellt oder sucht. Die Kollision umfasst nur
  die Blöcke, nicht die Gegenstände.

## Export nach Godot

Die Schaltfläche „Als GLB exportieren (Godot)“ schreibt das angezeigte Modell
mit Skelett, Texturen und allen Animationen in eine einzige `.glb`-Datei. Diese
in den Projektordner kopieren, Godot importiert sie von selbst.

- Geprüft mit Godot 4.8. Bewegte Texturen (Augen, Wasser) brauchen mindestens
  Godot 4.4, ältere Versionen zeigen nur Modell und Skelettanimation.
- Godot tastet Animationen beim Import mit 30 Bildern pro Sekunde ab. Für
  Switch-Modelle im Import-Dialog „FPS“ auf 60 stellen.
- Animationen, deren Name auf `_loop` endet, laufen in Godot automatisch in
  Schleife. Den Zusatz selbst entfernt Godot aus dem Namen.
- NDS-Modelle werden so verkleinert, dass ein Kartenfeld einem Meter entspricht,
  3DS-Modelle von Zentimetern in Meter umgerechnet.
- Exportiert wird die gewählte Variante (normal oder schillernd).
- Der Knoten `Material_Animation` ist unsichtbar und steuert die
  Texturanimationen. Bitte nicht löschen.

### Mehrere Modelle auf einmal

Kästchen vor den Modellen anhaken oder das Kästchen einer Gruppe für alle ihre
Modelle. Umschalt + Klick wählt einen Bereich, bei aktiver Suche wählt das
Kästchen der Gruppe nur die Treffer. „… Modelle exportieren“ unter der Liste
schreibt jedes Modell als eigene `.glb`-Datei nach `models`, mit einem Ordner
je Gruppe. Exportiert wird die normale
Variante. Während des Exports lässt sich der Viewer weiter benutzen.

### Karten der Welt

„Modelle als GLB exportieren (Godot)“ rechts in der Weltansicht schreibt die
angezeigte Karte in einen Unterordner, in Schwarz/Weiß in der gewählten
Jahreszeit. Mehrere Karten lassen sich im Reiter „Welt“ wie Modelle anhaken, dann
immer im Frühling.

- Jedes Gebäude und jeder Baum, den das Spiel einzeln platziert, ist ein eigenes
  Objekt mit Namen unter `Objects`. Der Untergrund liegt unter `Ground`. Gleiche
  Modelle teilen sich ihre Geometrie.
- Karmesin: Jede Welt wird ein Ordner mit einer Datei je Kachel von 500 × 500
  Metern, benannt nach Spalte, Reihe und größtem Ort, zum Beispiel
  `tile_08_05_levincia.glb`. Alle Kacheln behalten ihre Position und passen
  ohne Verschieben aneinander. Meer und andere sehr große Modelle stehen in
  `environment.glb`.
- Paldea ergibt 101 Dateien mit zusammen 2,5 GB und dauert einige Minuten.
- Karmesin: Der Boden bekommt eine fertig gemischte Textur mit etwa 12 cm je
  Bildpunkt. Modelle haben die verkleinerten Texturen der Weltansicht. In voller
  Auflösung lassen sie sich einzeln im Reiter „Modelle“ exportieren.
- Bewegtes Wasser läuft in der Animation `Umgebung`, die in Godot von selbst eine
  Schleife ist. Drehende Texturen stehen still.
- Die gemalte Kulisse (Himmel und Fernsicht) wird nicht exportiert.
- Geprüft mit Godot 4.8 und Blender 5.3.

## Reiter „Daten“

Für die Spiele für Game Boy, Game Boy Advance und Nintendo DS sowie für X, Y, Omega Rubin, Alpha Saphir, Sonne, Mond, Ultrasonne, Ultramond, Karmesin, Purpur, Legenden: Z-A, Legenden: Arceus, Schwert, Schild, Let's Go Pikachu und Evoli, Strahlender Diamant und Pokopia gibt es
neben Texturen und Sounds den Reiter „Daten“:

- Links stehen die Tabellen. Die Suche darüber gilt für alle zugleich und findet auch, was auf den
  gesuchten Namen verweist: „Pikachu“ zeigt unter „Wilde Pokémon“ alle Fundorte.
- Ein Klick auf eine Spalte sortiert. Rechts steht alles zur gewählten Zeile, rote Namen führen zum
  jeweiligen Eintrag, „Zurück“ wieder dorthin, woher man kam.
- Karten zeigen ihr Bild mit Personen, Warps, Schildern, versteckten Items und Auslösern. Jede Ebene
  lässt sich ausblenden, „Begehbarkeit“ färbt die Felder ein. Ein Klick auf einen Warp zeigt die
  Zielkarte mit der Zielposition, die Namen am Rand führen zu den Nachbarkarten.
- Skripte stehen als lesbare Befehle da, mit den Texten, die sie zeigen. Rot sind Befehle, deren
  Name unbekannt ist.
- Spiele mit mehreren Sprachen haben über den Tabellen eine Auswahl „Texte“. Die Suche findet dann
  auch Wörter der gewählten Sprache.
- „Alle Daten exportieren“ schreibt JSON-Dateien nach `Export/<Spielname>/data`.

## KI-Agenten (MCP)

Agenten wie Claude Code können die Spiele selbst durchsuchen, Modelle und Texturen als Bild
ansehen und alles exportieren. Dafür startet der Agent den Viewer mit `--mcp`, ohne Fenster
und ohne Server im Netzwerk. Den fertigen Befehl mit dem richtigen Pfad zeigt „Einstellungen“
→ „KI-Agenten verbinden (MCP) …“, zum Beispiel:

```powershell
claude mcp add --scope user pkm-rom-viewer -- "C:\Pfad\Pkm-Rom-Viewer.exe" --mcp
```

| Werkzeug | Zweck |
| --- | --- |
| `list_games` | Spiele mit Konsole und ob sie lesbar sind |
| `list_groups` | Kategorien eines Spiels mit Anzahl |
| `search_assets` | Modelle, Texturen, Sounds und Karten nach Name, Pfad und Kategorie |
| `asset_info` | Größe, Varianten, Texturen und Animationen eines Modells, Länge eines Sounds |
| `preview_assets` | Bild eines Modells oder einer Textur, auf Wunsch in einer Animation, bis zu 25 auf einmal |
| `export_assets` | Schreibt GLB, PNG und WAV und nennt die Pfade der Dateien |
| `list_tables` | Tabellen der Spieldaten mit Anzahl und Feldern |
| `search_data` | Pokémon, Attacken, Items, Trainer, Fundorte, Karten, Texte und Skripte, auch über das, worauf sie verweisen |
| `read_data` | Ganze Datensätze nach ID, mit den Namen aller genannten IDs |
| `export_data` | Schreibt die Spieldaten als JSON |

- Ohne Angabe landen die Dateien in `Export/<Spielname>`. Der Agent kann mit `folder` jeden
  anderen Ordner nennen. Gleichnamige Dateien darin werden ersetzt.
- `animations` begrenzt den Export auf bestimmte Animationen, das hält die Dateien klein.
- Mehr als 200 Dateien auf einmal exportiert der Agent nur, wenn er `max` ausdrücklich erhöht.
- Die Nummern (`id`) gelten, solange sich weder das Spiel noch die Version des Viewers ändert.

## Aktualisierungen

Beim Start fragt der Viewer im Hintergrund bei GitHub nach dem neuesten Release. Gibt
es eine neuere Version, erscheint oben rechts „Version … verfügbar“. Ein Klick darauf
zeigt die Neuerungen.

- **Installieren:** Erst „Aktualisieren und neu starten“ lädt die neue Exe, prüft Größe
  und SHA-256-Prüfsumme, setzt sie an die Stelle der alten und startet neu. Bis zum
  Austausch lässt sich der Download abbrechen. Läuft noch ein Export oder ein anderer
  Download, wartet der Neustart auf einen Klick.
- **Bei Fehlern** bleibt die bisherige Version erhalten. Der Ordner der Exe muss
  beschreibbar sein, sonst weist der Viewer darauf hin. Die alte Exe liegt bis zum
  nächsten Start als `.old` daneben.
- **Übertragung:** Die Abfrage enthält nur den Programmnamen `Pkm-Rom-Viewer`, keine
  Angaben zu dir, deinen Spielen oder deiner Version. Wie bei jeder Webseite sieht
  GitHub die IP-Adresse. Ohne Internet läuft der Viewer normal weiter.
- **Ab welcher Version:** Version 0.5.0 kennt diese Funktion noch nicht. Die erste
  Version mit ihr muss einmal von Hand heruntergeladen werden.
- Selbst gebaute Programme im Ordner `target` zeigen den Hinweis, ersetzen sich aber
  nicht.
