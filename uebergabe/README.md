# Übergabe: Sonne, Mond, Ultrasonne, Ultramond

Nur für die Weiterarbeit. **Diesen Ordner löschen, bevor die Gruppe auf main kommt.**
"Gesehen" heißt in den Dateien nachgesehen, "vermutet" aus Größe oder Namen geschlossen.

## Stand
- `src/n3ds/gf.rs` liest Modelle, Texturen, Shader und Pakete, `src/n3ds/gfmotion.rs` Bewegungen für Knochen, Texturen und
  Sichtbarkeit. Beides hängt nur an `probe` (`gf`, `gf-survey`), in der Oberfläche haben die vier Spiele weiter nur Sound.
- Jedes fünfte Pokémon-Modell in a/0/9/4 und die ersten Charaktere in a/1/7/0 von Sonne ließen sich lesen. Ein Bild davon hat
  noch niemand angesehen.
- `src/n3ds/data/files.rs` kennt die Paare SunMoon und Ultra, für diese Spiele ungeprüft.
- `bch.rs` ist umgebaut (Material, Eckpunkte und Abschluss getrennt, damit `gf.rs` sie mitbenutzt). X und Alpha Saphir sind nach
  den letzten Merges nicht mehr verglichen worden: zuerst nachholen (`probe looks`, `assets`, `data-export` gegen main).

## Nächste Schritte
1. `source.rs`: für `pair.seventh()` Einträge anlegen. Pokémon aus a/0/9/4, sonstige Modelle über `gf::collect`, Texturen über
   den Namen.
2. Mit `probe model-sheets` und `clip-sheet` ansehen: Texturen, Augen, Schillernd, Bewegungen.
3. `Names::read` und `text_archives` für die 7. Generation.
4. `data::known()` in `src/n3ds/data/mod.rs` erweitern, dann Tabellen, Trainer, wilde Pokémon.
5. Karten, Skripte, Weltansicht, Menübilder, README, Prüfungen. Danach Ultrasonne und Ultramond mit demselben Code.

## Archive von Sonne
- Texte: Spiel a/0/3/0-039 (122 Dateien je Sprache), Geschichte a/0/4/0-049 (776). Welche Nummer Deutsch ist, ist offen.
- Attacken a/0/1/1 (ein WD-Paket), Ei 012, Level 013, Entwicklungen 014 (64 Byte), Mega 015 (16), Pokémon 017 (84), Items 019.
- Trainer: Klassen a/1/0/4, Daten a/1/0/5 (20 Byte), Teams a/1/0/6. Kampfbaum a/2/7/7-280 (vermutet).
- Item-Icons a/0/6/1 und Pokémon-Icons a/0/6/2 (vermutet), Pokémon-Bilder a/2/4/0 (2315), kleine Bilder a/2/5/3 (1134). Die
  letzten beiden sind einzelne GFTexture. Menüs in vielen ALYT-Archiven.
- Pokémon a/0/9/4. Charaktere: Kampf a/1/7/0, Karte a/1/9/6. Spielerkleidung: Kampf a/1/7/2-195, Karte a/1/9/8-221.
- Karten a/0/8/2 (2761 Dateien, wiederholt BG, AE, AS). Zonen vermutlich a/0/7/7 oder a/0/9/1, Begegnungen in a/0/8/2.
- Kampfhintergründe a/0/8/1, Attackeneffekte a/0/8/7, Zwischensequenzen a/0/9/8, Himmel a/0/7/2, Feldeffekte a/1/1/4,
  Pokébälle a/2/5/1, Pokémon-Resort a/1/1/2 und a/1/6/4 (vermutet).
- Musik `data/sound/*.bcstm`, Effekte `niji_sound.bcsar`.
- **Ultrasonne:** a/0/9/4 hat 10549 Dateien, a/0/8/2 3696, aber a/1/7/0 nur 1 und a/1/9/6 243. Charaktere liegen dort anders.
  Archive deshalb am Inhalt erkennen, nicht an der Nummer.

## Pokémon: a/0/9/4
Datei 0: je Art 4 Byte mit erstem Modell (u16), Anzahl und Flags, wie in Alpha Saphir. Danach 9 Dateien je Modell:
- +0 PC-Paket: Modell, Schattenmodell, Shader (PS), Schatten-Shader, Augen-Liste
- +1 Texturen normal, +2 schillernd, +3 weitere, +4 bis +7 Bewegungen, +8 klein, unklar

Bewegungen haben keine Namen. Plätze, über gleiche Länge mit Alpha Saphir abgeglichen (`py/slots.py`):
- +4 Kampf: 0 ba10_waitA01, 1 waitB01, 3-5 ba01_landA-C01, 6 land01, 7 ba02_megaappeal01, 8-11 ba20_buturi01-04,
  12-15 ba21_tokusyu01-04, 16 ba30_damageS01, 17 ba41_down01, ab 19 Dauerschleifen. 10, 11 und 15 sind kaum belegt.
- +5: 0-25 wie die kw-Bewegungen in Alpha Saphir, ab 27 Schleifen
- +6 Karte: 0 stehen, 2 gehen, 3 rennen (2 und 3 vermutet), ab 14 Schleifen
- +7: 18-43 entspricht kw 0-25, ab 58 Schleifen

## GF-Format (Vorbild SPICA)
- Kennungen: Modell 0x15122117; Textur und Shader beide 0x15041213, unterschieden durch "texture"/"shader" ab Byte 8;
  Paket 0x00010000; Bewegung 0x00060000.
- Die Farbmischung steht im Shader gleichen Namens daneben, nicht im Material. Texturnamen enden im Material auf ".tga".
- Eckpunkte beginnen direkt hinter der Teileliste, nicht auf 16 ausgerichtet.
- Zahlen sind normiert: Byte/127, UByte/255, Short/32767, Knochennummern nicht.
- Drehungen: Achse mal halber Winkel, wenn Bit 31 der Flags 0 ist, sonst Euler. Über 255 Bilder: Zeiten als u16.

## X, Y, Alpha Saphir, Omega Rubin: was sonst nirgends steht
- Skriptbefehle: 8e50f765 get_var, 8e55f629 set_var, 133daa6a check_flag, 13413496 set_flag, accbbbd7 clear_flag,
  9adf1616 message, 2654de74 Item in Textpuffer, 0b144ec1 Trainerkampf, 3b30943f Trainertext, 6393be9a Sound, 6bb7fc1a Musik,
  70be961c Ruf. Trainerflag = Nummer + 1740 (Alpha Saphir).
- Läden, Geschenke, feste Kämpfe, Beeren und versteckte Items stehen im Programm (`code.bin`, `DllField.cro`). Der Viewer sucht
  sie dort nach Inhalt, siehe `src/n3ds/data`. Für die 7. Generation ist Ähnliches zu erwarten, aber nicht geprüft.

## Prüfskripte
`GAMES` ist der Ordner mit `gb`, `gba`, `nds`, `switch` und `3ds`. Node wird gebraucht, für `py` Python 3.
- `pruefung/snapshot.sh <probe.exe> <Ziel> small|switch|3ds`: Liste und Datenexport aller Spiele nacheinander, mit Prüfsummen
- `pruefung/compare.sh <alt> <neu>`: Spiele, die sich unterscheiden
- `pruefung/check.js <Daten> [Tabelle]`: leere und gleiche Felder, Positionen außerhalb, tote Warps
- `pruefung/editions.js <A> <B>`, `scripts.js <A> <B>`, `keys.js <A> <B> <Datei...>`: Unterschiede zweier Exporte
- `pruefung/words.js <Daten> src/gamedata/words.rs`: Felder und Werte ohne deutsches Wort
- `pruefung/glb.js <GLB...>`, `soft.js <GLB...>`: GLB zurücklesen, durchsichtige Eckpunkte in festen Materialien
- `pruefung/looksheets.sh <probe.exe> <Ziel>`: Übersichten von Karten und Kampfhintergründen, Farben aller Materialien
- `py/ctr.py`: ROM, GARC, Pakete und Texte lesen, `py/slots.py`: Abgleich der Bewegungen
- `probe marks <rom> "Gesamte Overworld"`: Einträge ohne Boden, `probe opacity <rom>`: falsch durchsichtige Materialien
