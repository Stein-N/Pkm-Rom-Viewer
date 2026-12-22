# Pkm ROM Viewer

Nativer Betrachter (Rust, egui, wgpu) für Modelle, Texturen, Animationen und
Sounds aus eigenen Spiel-Dumps. Es läuft kein Browser und kein Webserver mit.

## Unterstützte Spiele

| Plattform | Eingabe | Inhalt |
| --- | --- | --- |
| Nintendo DS | `.nds` | Nitro-3D-Modelle, Texturen, 5 Animationstypen, 2D-Grafiken, SDAT-Sound |
| Switch | entpackter Spielordner mit `romfs/arc/data.trpfd` | Trinity-Modelle, BNTX-Texturen, Skelett- und Materialanimationen, Wwise-Sound |

Getestet mit Pokémon Schwarz (DE) und Pokémon Karmesin 4.0.0. Andere NDS-Spiele
mit Nitro-Formaten öffnen sich ebenfalls, dort fehlen aber die lesbaren
Kategorienamen. Verschlüsselte Container (NSP, XCI, NCA) liest das Programm nicht.

## Starten

```powershell
cargo run --release
```

Spiele in einem Ordner `roms` neben dem Projekt erscheinen auf der Startseite.
Alternativ über die Schaltflächen oder per Drag & Drop öffnen. Der Ordner `roms`
steht in der `.gitignore` und gehört nicht ins Repository.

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

## Export nach Godot

Die Schaltfläche „Als GLB exportieren (Godot)“ schreibt das angezeigte Modell
mit Skelett, Texturen und allen Animationen in eine einzige `.glb`-Datei. Datei
in den Projektordner legen, Godot importiert sie von selbst.

- Geprüft mit Godot 4.8. Bewegte Texturen (Augen, Wasser) brauchen mindestens
  Godot 4.4, ältere Versionen zeigen nur Modell und Skelettanimation.
- Godot tastet Animationen beim Import mit 30 Bildern pro Sekunde ab. Für
  Switch-Modelle im Import-Dialog „FPS“ auf 60 stellen.
- Animationen, deren Name auf `_loop` endet, laufen in Godot automatisch in
  Schleife. Den Zusatz selbst entfernt Godot aus dem Namen.
- NDS-Modelle werden so verkleinert, dass ein Kartenfeld einem Meter entspricht.
- Exportiert wird die gewählte Variante (normal oder schillernd).
- Der Knoten `Material_Animation` ist unsichtbar und steuert die
  Texturanimationen. Bitte nicht löschen.

## Bekannte Grenzen

- Switch-Materialien sind angenähert. Spezialeffekte wie Feuer, Wasser und
  Augenglanz sehen im Spiel anders aus.
- Wwise speichert keine Namen, deshalb tragen Switch-Sounds nur Nummern.
- NDS-Animationen enthalten keinen Verweis auf ihr Modell. Der Viewer ordnet sie
  über Aufbau und Namen zu, dabei können unpassende Einträge auftauchen.
- DS-Musik wird durch einen eigenen Synthesizer erzeugt und weicht leicht vom
  Original ab.
- Die animierten Einzelteile der DS-Kampfsprites erscheinen als Rohgrafik.

## Aufbau

- `src/nds`: ROM-Dateisystem, Nitro-Formate, SDAT
- `src/switch`: TRPFS-Archive, Trinity-Formate, BNTX, Wwise
- `src/scene.rs`, `src/render.rs`: gemeinsames Modell und Renderer
- `src/export.rs`: GLB-Export
- `src/ui`, `src/app.rs`: Oberfläche
- `src/bin/probe.rs`: Kommandozeilenwerkzeug zum Untersuchen und Testen

Die Beschreibung des PtADPCM-Formats stammt aus dem Projekt
[vgmstream](https://github.com/vgmstream/vgmstream).
