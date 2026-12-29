# Pkm ROM Viewer

Nativer Betrachter (Rust, egui, wgpu) für Modelle, Texturen, Animationen und
Sounds aus eigenen Spiel-Dumps. Es läuft kein Browser und kein Webserver mit.

## Unterstützte Spiele

| Plattform | Eingabe | Inhalt |
| --- | --- | --- |
| Game Boy | `.gb`, `.gbc` | Sprites, Trainer, Karten, Kacheln, Musik, Effekte und Rufe von Rot bis Kristall |
| Game Boy Advance | `.gba` | Sprites, Icons, Trainer, Items, Figuren, Karten, Kacheln, Menüs, Musik, Effekte und Rufe von Rubin, Saphir, Smaragd, Feuerrot und Blattgrün |
| Nintendo DS | `.nds` | Nitro-3D-Modelle, Texturen, 5 Animationstypen, 2D-Grafiken, SDAT-Sound, zusammengesetzte Karten von Diamant bis Weiß 2 |
| Nintendo 3DS | entschlüsselte `.cia`, `.3ds`, `.cci`, `.cxi` | BCH-Modelle, die Modelle aus Sonne, Mond, Ultrasonne und Ultramond, PICA-Texturen, CLIM- und FLIM-Menübilder, Skelett-, Material- und Sichtbarkeitsanimationen, CSTM-, CWAV-, CSAR- und AAC-Sound |
| Switch | entpackter Spielordner mit `romfs/arc/data.trpfd` | Trinity-Modelle, BNTX-Texturen, Skelett- und Materialanimationen, Wwise-Sound |
| Switch (Let's Go, Schwert/Schild) | entpackter Spielordner mit `romfs/bin/archive` | GFBMDL-Modelle, GFBANM-Animationen, BNTX-Texturen, Menübilder, Wwise-Sound |
| Switch (Legenden: Arceus, Legenden: Z-A) | entpackter Spielordner mit `romfs` | Trinity-Modelle, Figuren aus Einzelteilen, Animationen, Texturen, Menübilder, Wwise-Sound |
| Switch (Strahlender Diamant) | entpackter Spielordner mit `romfs/Data` | Unity-Modelle mit Animationen, Texturen, Menübilder, Wwise-Sound, Weltansicht und Spieldaten |
| Switch 2 (Pokopia) | entpackter Spielordner mit `base/romfs/motor_asset_re` | G1M-Modelle mit Skelett, G2A-Animationen, G1T-Texturen, Menübilder, KTSR-Sound, Kartenstücke als Weltansicht und Spieldaten |

Spieldaten wie Pokémon, Trainer, Karten und Skripte gibt es für alle Pokémon-Spiele dieser Liste, Weltansichten ab
Diamant und Perl. Masters EX enthält nur Modelle.

Andere NDS- und 3DS-Spiele mit denselben Formaten öffnen sich ebenfalls. Dort sortiert
der Viewer nach dem Aufbau der Archive und den Namen im Spiel, das ist gröber.

Verschlüsselte ROMs und Container (auch NSP, XCI, NCA) liest das Programm nicht. 3DS-Dateien
mit dem Zusatz `legit` oder `piratelegit` im Namen sind verschlüsselt. Die Startseite zeigt
sie mit einem Schloss an und nennt den Ausweg: das Spiel noch einmal entschlüsselt auslesen.

## Herunterladen und starten

1. `Pkm-Rom-Viewer.exe` unter [Releases](https://github.com/Stein-N/Pkm-Rom-Viewer/releases) herunterladen
   und starten. Eine Installation ist nicht nötig.
2. Beim ersten Start einen Ort wählen. Dort entsteht der Ordner `PkmViewer`.
3. Eigene ROMs und entpackte Switch-Spiele in den passenden Unterordner von `PkmViewer/Games` legen
   oder in das Fenster ziehen.

Nötig sind Windows 10 oder 11 (64 Bit) und eine Grafikkarte mit DirectX 12 oder Vulkan. Für die großen Welten der
Switch-Spiele sollten 4 GB Arbeitsspeicher frei sein. Neue Versionen meldet der Viewer selbst.

Windows warnt beim ersten Start vielleicht vor einem unbekannten Herausgeber, weil die Exe nicht signiert ist.

Spiele sind nicht enthalten und werden auch nicht angeboten. Der Viewer liest nur, was du selbst ausgelesen hast,
und ändert daran nichts.

## Was er kann

- **Ansehen:** Modelle mit Animationen, Texturen, Sounds und Musik, dazu ganze Welten, durch die man fliegen kann.
- **Nachschlagen:** Pokémon, Attacken, Items, Trainer, Fundorte, Karten, Texte und Skripte in Tabellen, die
  aufeinander verweisen.
- **Exportieren:** Modelle und Karten als GLB, Texturen als PNG, Sounds als WAV und Spieldaten als JSON.
- **KI-Agenten:** Programme wie Claude Code können die Spiele über MCP selbst durchsuchen und exportieren.

## Mehr dazu

| Dokument | Inhalt |
| --- | --- |
| [Anleitung](docs/Anleitung.md) | Bedienung, Weltansicht, Export nach Godot, Ordner, Aktualisierungen, KI-Agenten |
| [Hinweise zu den Spielen](docs/Spiele.md) | Namen und Kategorien, Besonderheiten je Spiel, bekannte Grenzen |
| [Datenformat](docs/Datenformat.md) | Aufbau der JSON-Dateien und die Felder jedes Spiels |
| [Entwicklung](docs/Entwicklung.md) | Bauen, testen, Aufbau des Quelltexts, neue Versionen |
| [Neuerungen](CHANGELOG.md) | Was sich mit jeder Version geändert hat |

## Wenn etwas nicht klappt

Stürzt der Viewer ab oder öffnet er sich nicht, steht der Grund in `%APPDATA%\PkmViewer\Fehler.txt`. Unter
„Einstellungen“ öffnet „Fehlerprotokoll öffnen“ die Datei. Sie bleibt auf deinem Computer. Hänge sie gern an eine
[Fehlermeldung](https://github.com/Stein-N/Pkm-Rom-Viewer/issues) an, aber sieh vorher hinein: Es können Pfade
von deinem Computer darin stehen.

## Lizenz

Der Viewer steht unter der [MIT-Lizenz](LICENSE). Die enthaltenen Bibliotheken und ihre Lizenzen nennt
[THIRD-PARTY.txt](THIRD-PARTY.txt), im Programm unter „Einstellungen“ → „Lizenzen …“.

Dies ist ein Projekt von Fans. Es gehört nicht zu Nintendo, Creatures, GAME FREAK oder The Pokémon Company und wird
von ihnen nicht unterstützt. Pokémon und die Namen der Spiele sind Marken ihrer Inhaber.
