# Spieldaten im JSON-Format

Aus den Pokémon-Spielen für Game Boy, Game Boy Advance und Nintendo DS sowie aus X, Y, Omega Rubin, Alpha Saphir, Sonne, Mond, Ultrasonne, Ultramond, Karmesin, Purpur, beiden Legenden, Schwert, Schild, Let's Go, Strahlender Diamant und Pokopia liest der Viewer auch Werte, Karten, Texte und Skripte. Jeder
Datensatz ist ein JSON-Objekt mit `id` und `name`. Datensätze verweisen über diese IDs
aufeinander, zum Beispiel `"move": "move/33"`. Die IDs bleiben gleich, solange sich die ROM nicht
ändert. Bilder und Sounds nennen ihren Pfad im Viewer (`pokemon/25/front`, `cry/25`,
`music/2/ba`, `figure/3`, `map/24.4`). Texte stehen so da, wie sie in der ROM stehen, Pokémon haben
zusätzlich ihren deutschen Namen in `german`. Was ein Spiel nicht kennt, fehlt oder ist `null`.

Beim Export als JSON (UTF-8) entsteht dieser Ordner:

| Datei | Inhalt |
| --- | --- |
| `index.json` | `format` (Version des Formats, zurzeit 1), `game`, `tables` mit Datei und Anzahl je Tabelle, `notes` mit allem, was nicht gelesen werden konnte |
| `pokemon.json`, `moves.json`, … | eine Datei je Tabelle: `{"format": 1, "table": "pokemon", "records": {"pokemon/1": {…}, …}}` |
| `maps/<Karte>.json` | eine Datei je Karte, das Objekt der Karte selbst |
| `texts/<Sprache>.json` | nur bei Spielen mit mehreren Sprachen: `{"format": 1, "language": "en", "texts": {"text/…": "…"}}` mit denselben IDs wie `texts.json`, dort steht Deutsch |
| `assets.json` | zu jedem Bild und Sound, den ein Datensatz nennt: `kind`, `group` und `name` wie im Viewer und `file`, der Ort beim Export der Texturen und Sounds ohne Endung, etwa `textures/pokemon_sprites/025_pikachu_front`. Texturen aus zwei Bildern hängen `_<bild>` an, solche aus mehr Bildern haben dort einen Ordner |

**Was sich ändern kann:** Ab Version 1.0.0 des Viewers behalten Dateien, Tabellen und Felder ihren Namen und ihre
Bedeutung, solange `format` gleich bleibt. Neue Tabellen, Felder und Werte können jederzeit dazukommen, ein Programm sollte
Unbekanntes also überspringen. `format` steigt, wenn ein vorhandenes Feld wegfällt oder etwas anderes bedeutet. Davon
ausgenommen ist, was als unbekannt gekennzeichnet ist: Zahlen ohne Bedeutung und Namen wie `movement_12` oder
`action_2010` können richtige Namen bekommen.

In Godot genügt das zum Laden:

```gdscript
func load_records(file: String) -> Dictionary:
    return JSON.parse_string(FileAccess.get_file_as_string(file))["records"]

var pokemon := load_records("res://daten/pokemon.json")
var moves := load_records("res://daten/moves.json")
print(moves[pokemon["pokemon/25"]["level_moves"][0]["move"]]["name"])  # THUNDERSHOCK
```

Felder wie `picture`, `pictures`, `sprite`, `cry` und `music` nennen immer ein Bild oder einen Sound.

| Tabelle | ID | Wichtige Felder |
| --- | --- | --- |
| `pokemon` | `pokemon/<Pokédex-Nummer>` | `stats`, `types`, `abilities`, `evolutions`, `level_moves`, `machine_moves`, `egg_moves`, `held_items`, `dex`, `pictures`, `cry` |
| `moves` | `move/<Nr>` | `type`, `power`, `accuracy` (Prozent), `pp`, `effect`, `effect_chance`, `description` |
| `abilities` | `ability/<Nr>` | `description` |
| `items` | `item/<Nr>` | `price`, `pocket`, `description`, `teaches` (Attacke einer TM/VM), `held_effect`, `parameter` |
| `items`, Wirkung | | soweit das Spiel sie nennt: `restores_hp` und `restores_pp` (Zahl oder `quarter`, `half`, `all`), `cures`, `effort`, `friendship_change` (bei niedriger, mittlerer und hoher Freundschaft) |
| `types` | `type/<Nr>` | `attack_factors`: Wirkung auf jeden Typ (0, 0.5, 1, 2) |
| `trainers` | `trainer/<Klasse>/<Nr>` | `class`, `party` mit `pokemon`, `level`, `moves`, `item`, dazu `items`, `reward`, `picture` |
| `encounters` | `encounters/<Karte>` | `map`, `areas` mit `method`, `time`, `rate` und `slots` (`pokemon`, `min_level`, `max_level`, `chance`) |
| `maps` | `map/<Karte>` | siehe unten |
| `tilesets` | `tileset/<Nr>` | `passable_tiles`, `grass_tile` |
| `texts` | `text/<Ort>` | `text`, `used_by` mit `map` und `by` (`person/2`, `sign/0`, …) |
| `scripts` | `script/<Ort>` | `language`, `translated`, `commands`, `used_by` |

**Karten**

- `width` und `height` zählen Felder von 16 × 16 Pixeln. Alle Positionen `x` und `y` sind Felder ab
  der linken oberen Ecke.
- `fields.rows` enthält je Reihe eine Zeichenkette mit einem Zeichen je Feld, `fields.legend`
  erklärt die Zeichen: `.` frei, `#` blockiert, `w` Wasser, `g` hohes Gras, `v ^ < >` Kante, über die
  man nur in diese Richtung springt, `d` Tür, `t` Baum für Zerschneider, `c` Theke, `i` Eis,
  `f` Wasserfall, `o` Strudel.
- `barriers`: Seiten von Feldern (`side`), über die man nicht gehen kann, etwa bei Höhenstufen.
- `connections`: Nachbarkarten mit `direction` und `offset` in Feldern entlang der Kante.
- `warps`: `to_map`, `to_warp`, `to_x` und `to_y`. `to_last_map` führt dorthin zurück, woher man kam.
  Kommen mehrere Karten infrage, ist `to_map` leer und `possible_maps` nennt sie.
  `set_by_program` heißt, dass erst das laufende Spiel das Ziel festlegt, etwa in Aufzügen.
- `people`: `x`, `y`, `facing`, `movement`, `sprite`, `sight` (Sichtweite), `text` oder `script`, dazu
  `trainer` oder `item`. `signs`, `hidden_items` und `triggers` sind genauso aufgebaut.

**Texte:** `\n` ist ein Zeilenumbruch, eine Leerzeile ein neues Textfeld. Platzhalter stehen in
geschweiften Klammern: `{PLAYER}`, `{RIVAL}`, `{TEXT:CD6D}` für Text und `{NUMBER:D11E}` für eine Zahl
aus dem Arbeitsspeicher.

**Skripte**

- Gold, Silber und Kristall: `commands` ist eine Liste mit `command` und den Argumenten als
  benannte Felder. `label` markiert ein Sprungziel, `to` einen Sprung dorthin. `event` und `flag`
  sind die Nummern der Schalter im Spielstand.
- Rubin bis Blattgrün: genauso, dazu `variable` und Werte wie `"VAR_0x4001"` für Variablen und
  `condition` für Sprünge (`equal`, `less`, …). `memory` und `program` sind Adressen, deren Inhalt
  nur das laufende Spiel kennt. `special` nennt die Nummer einer Routine in Maschinencode, was sie
  tut, sagt der Viewer nicht.
- Rot, Blau und Gelb haben keine Skriptsprache. `language` ist dort `machine_code` und
  `translated` immer `false`. Zu erkennen sind nur `texts`, `gives_items`, `starts_battles` und die
  Event-Flags (`sets_events`, `clears_events`, `checks_events`). Den Ablauf dazwischen nennt der
  Viewer nicht.

**Wilde Pokémon in Gold, Silber und Kristall:** `headbutt` und `headbutt_rare` sind die beiden Listen
für Kopfnuss, die zweite gilt für seltene Bäume. Angeln steht bei jeder Karte mit Wasser. Es fehlen
das Käferturnier, die umherziehenden Pokémon und das vermehrte Auftreten beim Angeln.

**Zusätzlich auf dem Game Boy Advance**

- Pokémon: `abilities`, `tutor_moves`, `effort` (Fleißpunkte), `friendship`, `color`, `icon`,
  `safari_flee_rate`, `dex` mit `height_m` und `weight_kg`. Deoxys hat `forms` mit den Werten der
  Form, die das Spiel verwendet.
- Attacken: `target`, `priority` und `flags`. Ob sie physisch oder speziell sind, entscheidet der
  Typ (`types`, Feld `damage`).
- Trainer: `trainer/<Klasse>/<Nummer>` mit der Nummer aus den Skripten, `battle` (`single`,
  `double`) und `iv` je Pokémon.
- Wilde Pokémon: `rate_value` ist der Rohwert, `rate` die Chance je Schritt in Prozent, die sich
  daraus ohne Items und Fähigkeiten ergibt. Eine Höhle mit mehreren Listen hat Einträge wie
  `encounters/24.73/2`.
- Karten: `fields.elevation` nennt je Feld die Höhenstufe als Hexadezimalziffer. Zwischen
  Feldern verschiedener Stufen kommt man nicht hin und her, `0` und `f` passen zu jeder. Dazu
  `weather`, `needs_flash`, `second_tileset` und `layout`.
- Personen: `sprite_size` (Größe eines Einzelbildes, auf dem Game Boy immer 16 × 16), `elevation`,
  `sees_all_directions`, `berry_tree`. Das Bild einer Figur enthält die Einzelbilder nebeneinander,
  zuerst nach unten, oben und links; rechts ist links gespiegelt. Mit `copy_of` zeigen Feuerrot und
  Blattgrün Personen der Nachbarkarte am Rand.
- `event_hides` ist der Schalter, bei dem eine Person fehlt. `triggers` starten, wenn `variable`
  den Wert `value` hat, oder ändern das `weather`.
- `callstd` mit `obtain_item` oder `find_item` nennt in `item` und `quantity`, was man bekommt.
- Was nur im Programmcode steht, fehlt, zum Beispiel die Angelplätze von Barschwa auf Route 119.
- Warps mit `set_by_program` haben ein Ziel, das ein Skript vorher setzt (`setdynamicwarp`). In
  Rubin, Saphir und Smaragd liegen einige Ankunftsfelder am Hafen ein Feld außerhalb der Karte.
  So stehen sie in der ROM.

**Zusätzlich auf dem Nintendo DS**

Gelesen werden Diamant, Perl, Platin, HeartGold, SoulSilver, Schwarz, Weiß und Schwarz 2/Weiß 2. Alle
Felder von oben gelten auch hier. Pfade von Bildern und Sounds nennen das Archiv in der ROM, zum
Beispiel `a/0/0/4#9900`. Karten heißen `map/<Nummer>` wie im Spiel.

- Pokémon: ab Schwarz `hidden_ability`. `forms` nennt je Form nur, was von der üblichen abweicht.
  `form_count` zählt auch Formen, die nur anders aussehen.
- Attacken: `category` (`physical`, `special`, `status`). Ab Schwarz dazu `stat_changes`, `hits`,
  `condition`, `critical_stage`, `flinch_chance`, `drain_percent` und `heal_percent`.
- Items: `use_in_field` und `use_in_battle` nennen die Nummer der Wirkung, `fling_power` die Stärke
  von Schleuder.
- Trainer: `battle` kennt auch `triple` und `rotation`. `lines` sind die Texte im Kampf mit `when`
  (`before`, `beaten`, `last_pokemon`, …). `behavior` ist der Rohwert für die Klugheit des Gegners.
  Preisgeld (`reward`) steht nur bei Schwarz bis Weiß 2, ebenso `heals` und `prize` (ein Item).
- Wilde Pokémon: `rate` ist `null`, weil das Programm den Rohwert `rate_value` noch verändert. Die
  `chance` der Plätze ist die Wahrscheinlichkeit in Prozent. Felder je Gebiet:
  - `time` (`morning`, `day`, `night`), `season` (ab Schwarz), `swarm`, `radio` (HeartGold und
    SoulSilver) und `game_in_second_slot` (Diamant bis Platin, Modul im GBA-Schacht)
  - `method` zusätzlich: `poke_radar`, `headbutt` mit `tree`, `dark_grass`, `rustling_grass`,
    `rippling_water`, `super_rod_rippling_water`, `honey_tree`, `hidden_grotto`, `bug_contest`
  - Bei Schwarm, Pokéradar, Radio und GBA-Schacht stehen nur die Plätze, die sich ändern. Der Rest
    bleibt wie in den anderen Listen.
  - Ohne eigene Karte: `encounters/honey_trees`, `encounters/great_marsh`,
    `encounters/trophy_garden`, `encounters/bug_contest`, `encounters/safari.<Nr>` und
    `encounters/grotto.<Nr>`, mit einem Hinweis in `note`
- Karten: `matrix` (`number`, `x`, `y`, `width`, `height` in Kartenteilen von 32 × 32 Feldern),
  `place` (Name des Ortes), `inner_name` (nur vierte Generation), `area`, `part_of` (Hauptkarte),
  `music_by_time` nach Tages- oder Jahreszeit, `scenes` und `callbacks` (Skripte beim Betreten und
  Laden). `environment` und `region` gibt es nur in der vierten Generation. Eine Zahl in
  `weather` hat eine Bedeutung, die der Viewer nicht kennt.
- `picture` einer Karte ist die Draufsicht aus der Weltansicht mit 16 Pixeln je Feld.
- `heights` ist die Höhe des Bodens in Feldern: eine Zahl für die ganze Karte oder eine Liste je
  Reihe. `levels` nennt Felder mit mehreren Ebenen, etwa unter Brücken, von oben nach unten.
- Weitere Zeichen in `fields.rows`: `G` dunkles Gras, `r` Kletterwand, `m` Sumpf, `s` tiefer
  Schnee, `a` tiefer Sand und ein Leerzeichen für Felder, die nicht zur Karte gehören.
- Personen: `height`, `range` (Felder, die sie sich entfernen) und `sprite_number`. Ohne `sprite`
  ist die Figur ein Modell oder wird erst im Spiel bestimmt. In Schwarz bis Weiß 2 heißen Bewegungen
  `movement_<Nummer>`, ihre Bedeutung liest der Viewer nicht.
- Warps und Auslöser haben `width` und `depth`. Mit `on_rail` (`line`, `along`, `beside`) liegt
  etwas auf einer Linie statt im Raster, `x` und `y` sind dann `null`.
- Texte: `{ITEM:1}`, `{POKEMON:0}` und andere setzt das Spiel ein, die Zahl ist der Platz im Speicher.
  `{WAIT:20}` ist eine Pause, `{COLOR:1}` eine Farbe, `{CODE:…}` ein Befehl ohne bekannte Bedeutung.
- Skripte: Bei `"command": "unknown"` stehen `number` und `arguments`, die Anzahl nennt
  `unknown_commands`. Länge und Art der Argumente sind aus dem Programm der Spiele gemessen, die Namen
  der Befehle stammen aus öffentlichen Beschreibungen. `undecodable` heißt, dass dort kein Befehl
  steht, das Skript ist dann ab hier nicht übersetzt (`translated` ist `false`). `"condition": "stack"`
  verwendet das Ergebnis der Vergleiche davor. Was Minispiele, Zwischensequenzen und Kampfanlagen im
  Programm selbst tun, steht nicht in den Skripten und fehlt.
- Nicht enthalten sind die Preisgelder von Diamant bis SoulSilver und die Schwärme von Schwarz und
  Weiß. Nicht getestet sind Schwarz 2 und andere Sprachen als Deutsch.

**Zusätzlich in X, Y, Omega Rubin und Alpha Saphir**

Die Archive in der ROM heißen nur `a/<Nr>/<Nr>/<Nr>`. Der Viewer sieht zuerst am üblichen Ort nach und erkennt sie sonst am Inhalt.

| Daten | Omega Rubin und Alpha Saphir | X und Y |
| --- | --- | --- |
| Pokémon, Attacken nach Level, Entwicklungen, Mega-Entwicklungen, Ei-Attacken | `a/1/9/5`, `a/1/9/1`, `a/1/9/2`, `a/1/9/3`, `a/1/9/0` | `a/2/1/8`, `a/2/1/4`, `a/2/1/5`, `a/2/1/6`, `a/2/1/3` |
| Attacken, Items | `a/1/8/9` (Paket „WD“), `a/1/9/7` | `a/2/1/2`, `a/2/2/0` |
| Trainer, Klassen, Teams, Texte im Kampf | `a/0/3/6`, `a/0/3/7`, `a/0/3/8`, `a/1/3/5` | `a/0/3/8`, `a/0/3/9`, `a/0/4/0`, `a/1/4/2` |
| Kampfhaus | `a/1/8/2` bis `a/1/8/5` | `a/2/0/3` bis `a/2/0/7` |
| Karten mit Personen, Warps, Schildern, Auslösern, Skripten und wilden Pokémon (Paket „ZO“, eine Datei je Karte) | `a/0/1/3` | `a/0/1/2` |
| Kartenraster (Paket „MM“), Kartenteile mit Feldern und Kollision (Paket „GR“) | `a/0/4/0`, `a/0/3/9` | `a/0/4/2`, `a/0/4/1` |
| Gemeinsame Skripte (Pawn, 32 Bit) | `a/0/2/9` | `a/0/3/1` |
| Texte: Menüs und Listen, Geschichte, je Sprache eine Datei | `a/0/7/1` bis `a/0/7/8`, `a/0/7/9` bis `a/0/8/6` | `a/0/7/2` bis `a/0/7/9`, `a/0/8/0` bis `a/0/8/7` |
| TMs, Händler, Tausche, Nummern der Musik und der gemeinsamen Skripte | im Programm (`code.bin`) | ebenso |
| Versteckte Items | im Programm, zwei Listen hintereinander | im Programm, die Items selbst im Skript 8000 |
| Geschenke und feste Begegnungen | `DllField.cro` | ebenso, auch die Kontaktsafari |
| Wachstum der Beeren | `DllField.cro` | im Programm |
| Typentabelle, regionaler Pokédex | `DllBattle.cro`, `DllSangoZukan.cro` | `DllBattle.cro`, `a/1/3/9` |

- Karten sind wie bei den DS-Spielen Raster aus Feldern, die IDs heißen `map/<Nummer>`. `matrix` misst in Blöcken von 10 × 10
  Feldern (`fields`), denn so genau teilen sich mehrere Karten ein Raster. `heights` stammt aus den Dreiecken der Kollision.
  `setup` ist das Skript, das die Karte aufbaut. Das Wetter setzen meist Skripte, fest steht nur der Sandsturm auf Route 111.
- Pokémon: `mega_evolutions` nennt je Mega-Entwicklung `to_form` und den Stein (`item`) oder die nötige Attacke
  (`knows_move`), `primal_reversion` die Protomorphose. Welcher Edelstein zu welchem Pokémon gehört, steht im Viewer, nicht
  in einer Tabelle des Spiels. `dex_numbers` enthält den Hoenn-Pokédex oder die drei von Kalos. `affection` ist die Zuneigung aus PokéMonAmi.
- Trainer: `gift` in `lines` ist der Text, mit dem ein Trainer nach dem Kampf etwas verschenkt. Trainer des Kampfhauses heißen
  `trainer/maison.…` und haben statt eines festen Teams `party_choices`, aus denen das Spiel wählt. 510 Fleißpunkte
  verteilen sich dort gleichmäßig auf die genannten Werte. Die Trainer des Kampfschlosses stehen bei den übrigen, erkennbar an
  Klassen wie `Baron` oder `Herzogin`.
- Wilde Pokémon: `long_grass`, `dexnav` und `horde` (fünf Pokémon zugleich, `chance` steht bei der Gruppe). Die
  Wahrscheinlichkeiten stehen im Programm. In X und Y haben `yellow_flowers`, `purple_flowers`, `red_flowers` und
  `rough_terrain` eigene Listen. `friend_safari` nennt je Typ (`with_type`) und Platz (`slot`) die Pokémon, von denen jeder
  Kontakt eines hat. Level und Wahrscheinlichkeit stehen nicht dabei.
- Illumina City, zwei Arenen und wenige andere Karten in X und Y haben gebogene Wege. Dort steht zusätzlich `on_rail` mit der
  Nummer der Linie, `along` und `beside`, `x` und `y` sind das Feld darunter. `facing`, `width` und `depth` gelten dann
  entlang der Linie. `fields` zeigt dort, was von den Linien aus begehbar ist. Bei 44 Einträgen in Illumina City und den Arenen von Tempera und Fluxia City fehlt die Linie in den
  Kartendaten, ihre Position bleibt leer.
- Händler: `shop/general` ist der Pokémon-Supermarkt, `badges` nennt die nötigen Orden. `currency` kann auch `battle_points`
  oder `poke_miles` sein, Attacken-Lehrer nennen `move` statt `item`. `used_by` sagt, wer verkauft oder verschenkt.
- Skripte: `script/<Karte>.<Nummer>` gehört zu einer Karte, `script/<Nummer>` ab 2000 ist gemeinsam. Was mehrere Dateien
  gemeinsam haben, steht als `script/library.<Prüfsumme>`. Funktionen des Programms kennt das Spiel nur mit einer Prüfsumme.
  32 davon tragen einen Namen wie `set_flag` oder `start_trainer_battle`, der aus ihrer Verwendung erschlossen ist. Alle
  anderen heißen `native_<Prüfsumme>` und tragen `"unknown": "machine_code"`, das ist rund ein Drittel der Aufrufe.
  Texte, Flags, Variablen, Items, Trainer und Musik in den Argumenten sind aufgelöst.
- Items: `natural_gift_type` und `natural_gift_power` gelten für Beerenkräfte. `cures`, `restores_hp`, `restores_pp`, `effort`
  und `friendship_change` sagen, was ein Item bewirkt. Die drei Werte bei `friendship_change` gelten für niedrige, mittlere
  und hohe Freundschaft. `growth` nennt den kleinsten und größten Ertrag einer Beere und ihre Dauer als Zahl des Spiels
  (4 bis 20). In welcher Einheit sie zählt, ist nicht bestimmt.
- Versteckte Items: Wo `one_of` steht, liegt durch Zufall eines von mehreren Items. Diese Fundstellen füllt das Spiel wieder auf.
- Geschenke: Bei 31 der 99 Einträge fehlt `place`, in X und Y bei 10 von 41. Welches Pokémon es dort wird, etwa bei den
  Startern, entscheidet das Programm, oder die Nummer kommt in keinem Skript vor.
- Nicht enthalten: Wettbewerbe, das Angebot an Dekorationen, Items, die wilde Pokémon über das DexNav tragen, was aus Beeren in
  X und Y entstehen kann, und die Reihenfolge der Kämpfe im Kampfhaus. Personen mit einer Zahl in `facing` blicken in eine
  Richtung, deren Bedeutung nicht geprüft ist. 111 Trainer ohne Namen sind Platzhalter, in X und Y sind es 210. Das Wetter
  fehlt in X und Y, an seiner Stelle steht eine Nummer für die Gegend.

**Zusätzlich in Sonne und Mond**

Beide Spiele haben denselben Aufbau. Auch hier heißen die Archive nur `a/<Nr>/<Nr>/<Nr>`.

| Daten | Ort im Spiel |
| --- | --- |
| Pokémon (84 Byte), Attacken nach Level, Entwicklungen, Mega-Entwicklungen, Ei-Attacken | `a/0/1/7`, `a/0/1/3`, `a/0/1/4`, `a/0/1/5`, `a/0/1/2` |
| Attacken (Paket „WD“, 40 Byte), Items | `a/0/1/1`, `a/0/1/9` |
| Klassen (20 Byte), Trainer (20 Byte), Teams (32 Byte je Pokémon), Texte im Kampf | `a/1/0/4`, `a/1/0/5`, `a/1/0/6`, `a/1/1/7` und `a/1/1/8` |
| Kampfbaum: Pokémon und Trainer | `a/2/7/7` bis `a/2/8/0` |
| Karten: Ort, Musik, Texte, Startpunkt | `a/0/7/7` (84 Byte je Karte) |
| Welten mit ihren Gebieten und Umrissen (Paket „WD“) | `a/0/9/1` |
| Gebiete, je 11 Dateien: Einträge der Karten (Paket „ED“, 16 Listen), Gelände, Objekte, wilde Pokémon, Skripte | `a/0/8/2` |
| Kartenteile von 42 × 42 Metern | `a/0/8/6` |
| Gemeinsame Skripte (Pawn, 32 Bit) und ihre Nummern | `a/0/9/2`, `a/1/3/9` |
| Geschenke, feste Kämpfe, Tausche | `a/1/5/5` |
| Regionale Pokédexe | `a/1/5/2` |
| Texte: Menüs und Listen, Geschichte, je Sprache eine Datei | `a/0/3/0` bis `a/0/3/9`, `a/0/4/0` bis `a/0/4/9` |
| Händler, TMs | `Shop.cro`, im Programm (`code.bin`) |
| Modelle: Pokémon, Personen auf Karten, Trainer im Kampf | `a/0/9/4`, `a/1/9/6`, `a/1/7/0` |
| Bilder: Pokémon, kleine Bilder, Icons, Items | `a/2/4/0`, `a/2/5/3`, `a/0/6/2`, `a/0/6/1` |
| Sound | `niji_sound.bcsar`, Rufe `a/0/7/3` |

- Karten haben dieselbe Form wie in Schwert und Schild: `"unit": "meters"`, `position` ist `[x, Höhe, z]`, `rotation` in Grad.
  `map/<Nummer>` ist eine Karte, `map/world.<Nummer>` eine Welt aus mehreren, `part_of` verweist auf sie. `world_view` nennt den Eintrag
  der Weltansicht. `music_by_time` steht da, wo tags und nachts etwas anderes läuft. `event_hides` ist die Nummer des Flags.
- Auslöser: `kind` ist `script` (eine Fläche, die man betritt), `event` (eine Szene der Geschichte, die läuft, sobald `variable` den Wert
  `value` hat), `object` (Fernseher, PCs, Schalter, mit dem Namen des Modells in `object`), `zygarde_cell` und `zygarde_core` (95 Zellen und
  5 Kerne), `fishing`, `berry_tree` (mit den möglichen Beeren in `one_of`) oder `ambush`, eine Stelle, an der ein Pokémon aus dem Gebüsch
  oder dem Boden kommt. Personen ohne `script` bewegt nur die Geschichte. Reine Dekoration steht nicht in den Listen.
- Wilde Pokémon: `time` ist leer, wenn die Liste Tag und Nacht gilt. `calls` nennt, wen ein Pokémon mit welcher Wahrscheinlichkeit
  zu Hilfe ruft, `weather_calls`, wer nur bei Regen, Hagel oder Sandsturm kommt. `fishing_bubbles` gilt, wo es sprudelt. Eine Karte kann
  dieselbe `method` mehrfach haben, jede Wiese hat ihre eigene Liste. Listen, die nur den Platzhalter Peppeck enthalten, fehlen.
- Attacken: `z_move` ist die Z-Attacke, zu der eine Attacke wird, `z_power` ihre Stärke, `z_effect` der Zusatz bei Status-Attacken.
  `own_z_move` bei Pokémon nennt Kristall, nötige Attacke und Z-Attacke, die nur dieses Pokémon hat.
- Trainer: Im Team stehen `nature`, `ev` und `iv` je Wert, wenn sie sich unterscheiden. `trainer/tree.…` sind die Gegner im Kampfbaum.
  `battle` ist bei allen `single`, so steht es im Spiel. Doppelkämpfe startet das Skript mit zwei Trainern, zu erkennen an der Zeile
  `first_needs_two_pokemon` in `lines`.
  Den Kampf um den Champtitel gegen Professor Kukui gibt es dreimal, je nach dem eigenen Starter.
- Händler: `trials` ist die Zahl der bestandenen Prüfungen, ab der der Pokémon-Supermarkt ein Item führt.
- Chinesisch: Die Zeichen der Pokémon-Namen haben im Spiel eigene Nummern. Der Viewer übersetzt sie über eine Tabelle in übliche Zeichen.
- Geschenke: Bei 132 der 164 Einträge fehlt `place`. Viele davon sind Begleiter im Kampf oder Ultrabestien, die das Programm auswählt.
- Skripte: 5 weitere Funktionen haben einen Namen (`show_message`, `start_trainer_battle`, `start_fixed_battle`, `give_pokemon`,
  `open_shop`), alle anderen heißen `native_<Prüfsumme>`.
- Nicht enthalten: Kampfstätten außer dem Kampfbaum, PokéPelago, Festival-Plaza, die Wirkung der Herrscher-Aura, die Erträge der Beeren und die
  Stelle, an der das Spiel einen Trainer hinter einem Skript auswählt. 104 Trainer ohne Namen sind Platzhalter. Bilder der Trainer gibt es nicht.

**Zusätzlich in Ultrasonne und Ultramond**

Beide haben den Aufbau von Sonne und Mond, aber viele Archive tragen eine andere Nummer, teils sogar je Edition. Der Viewer erkennt
sie an ihrem Inhalt.

- Attacken-Lehrer: `tutor_moves` nennt alle 67 Attacken, die Reihenfolge steht im Programm. Die vier Lehrer sind `shop/tutor.0` bis
  `shop/tutor.3` mit Preisen in Gewinnpunkten (`Shop.cro`).
- Auslöser: `totem_sticker` sind die 98 Stellen mit einem Herrscher-Sticker.
- Items: `rotom_powers` ist die Tasche mit den Rotom-Kräften.
- Geschenke: Bei 227 der 294 Einträge fehlt `place`. Die meisten sind Pokémon hinter den Ultrapforten, die das Skript auslost, oder
  Begleiter im Kampf.
- Trainer: 140 ohne Namen sind Platzhalter und fehlen. Veteranin Alana (`trainer/18/574`) hat im Spiel kein Team.
- Skripte: Eines gibt einer Funktion weniger Werte, als sie verlangt. Dort steht `"expression": "?"`.
- Nicht enthalten, zusätzlich zu Sonne und Mond: die Regeln, nach denen das Spiel Ultrapforten auslost, und Mantax-Surfen.

**Zusätzlich in Karmesin und Purpur**

Woher die Daten kommen:

| Daten | Ort im Spiel |
| --- | --- |
| Pokémon, Attacken | `avalon/data/personal_array.bin`, `waza_array.bin` (FlatBuffers ohne Schema) |
| Items, Trainer, wilde Pokémon, Raids, Läden, Gebiete | `world/data/…` (FlatBuffers). Daneben liegt ein Schema mit den Namen der Felder, der Viewer findet die Dateien über den Typ darin |
| Karten | `world/scene/…` (TRSCN), Kollision als Havok-Dateien (TRCOL) |
| Texte | `message/dat/<Sprache>/` mit einer Datei für die Zeilen und einer für ihre Namen |
| Skripte | `script/lua/bin/release/main` und `main_dynamic` (Haxe, übersetzt in Lua 5.4) |
| Typentabelle | im Programm `exefs/main`, ohne diese Datei fehlt sie |

- Neue Tabellen: `natures` (Wesen mit `raises` und `lowers`), `recipes` (TMs und Sandwiches, deren Zutaten nur einen `inner_name` haben), `shops`,
  `gifts` (`kind`: `gift`, `trade` oder `battle` für Pokémon, gegen die ein Skript kämpfen lässt) und
  `rewards` (Raids, Pokédex, Fundstellen).
- Pokémon: `forms` nennt je Form, was von der üblichen abweicht, mit `form_name`. `in_game` sagt, ob
  es das Pokémon in diesem Spiel gibt. Dazu `reminder_moves`, `dex_numbers` je Region, `drops`,
  `hatches_as` und `dex.texts_by_edition`. Bei `level_moves` ohne Level steht in `when`, ob das Pokémon
  die Attacke bei der Entwicklung lernt.
- Trainer: `trainer/<Name im Spiel>`. Im Team stehen `tera_type`, `nature`, `iv` (oder `perfect_ivs`),
  `ev`, `ability` und `gender`. Entscheidet der Zufall über die Fähigkeit, ist sie leer und
  `ability_choice` nennt die Auswahl. `money_rate` ist der Rohwert für das Preisgeld.
- Wilde Pokémon: je Gebiet nach `method` (`overworld`, `water`, `underwater`, `air`) und `terrain`. Das Spiel
  wählt unter denen, die gerade passen, deshalb steht statt der `chance` die Gewichtung `weight`.
  `times`, `edition`, `group`, `outbreak_weight` und `needs_flag` stehen beim Pokémon. Raids haben
  eigene Einträge wie `encounters/raid.paldea.3` mit `stars`. `encounters/raid.events` sind die Event-Raids,
  die im Spiel selbst liegen.
- Karten messen in Metern (`"unit": "meters"`): `position` ist `[x, Höhe, z]`, `rotation` die Drehung in Grad,
  0 blickt nach +z. Statt `width` und `height` gibt es `bounds`. Ein Raster (`fields`) gibt es nicht,
  dafür in `collision` jede Kollisionsform mit Name, Ort und Drehung.
- `map/paldea`, `map/kitakami` und `map/blueberry` sind die offenen Welten. Ihre Gebiete sind eigene Karten
  mit `part_of`. Räume heißen wie im Spiel, etwa `map/a_t01_i01`. Karten mit `map/scene.…` sind Szenen, zu
  denen das Spiel keinen Ort nennt.
- Neue Listen: `items`, `pokemon` (feste Plätze), `raid_dens`, `fly_points`. `position` ist leer, wenn das
  Spiel für einen Flugpunkt keinen Ort nennt. Kollisionsformen am Ursprung haben ihren Ort schon in den Punkten. `warps` haben `to_position`, bei
  Läden ohne Innenraum `shop`. `talks` sind Texte mit Bedingung. `scene` ist die Szenendatei.
- Texte: `text/<Ordner>/<Datei>/<Name>`. `{GENDER:er|sie}` sind Fassungen für männliche und weibliche
  Spielfiguren, `{COUNT:1:|n}` für Einzahl und Mehrzahl, `{EDITION:…|…}` für Karmesin und Purpur.
- Skripte: `script/<Ereignis>.<Funktion>`. `command` ist die aufgerufene Funktion, `arguments` ihre Werte,
  `result` der Name des Ergebnisses für spätere Befehle. `set`, `if`, `goto`, `for` und `return` geben den
  Ablauf wieder. Das Spiel speichert Namen nur als Prüfsumme. Etwa 77 Prozent der Aufrufe sind vollständig benannt,
  die übrigen tragen die Prüfsumme und `"unknown": "name"`. Bei `"unknown": "class"` ist nur
  die Klasse unbekannt, der Name der Funktion steht da. Der Hinweis im Viewer zählt diese nicht mit. `"unknown": "machine_code"` sind Funktionen
  des Programms selbst.
- 15 Räume haben Türen, deren Gegenstück im Spiel fehlt. In diese Räume führt auch keine Tür hinein.
- Nicht enthalten: Musik der Gebiete als Datei (nur `music_name`), die Wege der Passanten, die Kleidung
  der Läden, das Preisgeld in Pokédollar, die Aufgaben, Kollisionsformen ohne Netz (Kugeln, Quader) und
  Hilfsfunktionen der Skripte, die zu keinem Ereignis gehören.

**Zusätzlich in Legenden: Z-A und Legenden: Arceus**

| Daten | Legenden: Z-A | Legenden: Arceus |
| --- | --- | --- |
| Pokémon, Attacken | `avalon/data/…` wie in Karmesin | `bin/pml/…`, je Attacke eine Datei |
| Items | Datei im Paket `world/exl/donut`, erkannt an den Namen der Symbole | `bin/pml/item/item.dat` |
| Personen, Pokémon, Items auf der Karte | `world/ik_data/…` (FlatBuffers mit Schema) | `bin/field/param/placement/…` in `resident_release.gfpak` |
| Türen, Aufgaben, Auslöser | `ik_event/bin/…` (FlatBuffers ohne Schema) | `bin/event/event_progress/…` |
| Skripte | `script/lua/bin/release/` (Lua 5.4, Namen als Prüfsumme) | `bin/haxe/release/` (Lua 5.3, Namen im Klartext) |
| Gelände | nur Modelle, kein Höhenraster | Höhenraster und Pflanzen in `bin/archive/field/terrain/` |

- Neue Tabelle `quests`: Aufgaben mit `steps` (Beschreibung, Ziel, Orte) und `prizes`. `kind` ist `main_quest`,
  `side_quest` oder in Z-A auch `dlc` und `research` (Magnolias Forschung). In Arceus steht der Auftraggeber in `client`.
- Attacken haben in Z-A `cooldown_seconds`, `range_m` (kleinste und größte Reichweite), `effect_seconds` und
  `mega_power`, in Arceus `strong_style` und `agile_style`. Dort sagt `mastered_at` bei `level_moves`, ab
  welchem Level das Pokémon die Attacke gemeistert hat.
- Trainer haben in Z-A `rank`, `mega_evolves`, `sight` und `hearing_range`, ihre Pokémon `plus_moves`. Nur ein Teil
  hat einen eigenen Namen, die übrigen heißen wie im Spiel, etwa `za_rank_b_01`.
- Wilde Pokémon: `alpha` markiert Elite-Pokémon in Arceus, `alpha_chance` und `alpha_extra_levels` gelten in Z-A. In
  Arceus stehen `time_factors` und `weather_factors` in der Reihenfolge des Spiels, −1 heißt „wie üblich“.
- Karten: In Z-A gehören Straßen, Bezirke und Sektoren mit `part_of` zu `map/t1`. In Arceus nennt `belongs_to`
  das Gebiet, zu dem ein Raum gehört. Die Ausdehnung richtet sich dort nach dem Inhalt, denn das Spiel nennt keine.
- Auslöser stehen in der Tabelle `scripts` als `script/trigger.<Objekt>` mit `"language": "table"`. `when`
  beginnt einen Fall mit seiner Bedingung. In Z-A steht hinter einer Bedingung in eckigen Klammern die Nummer
  des Vergleichs, deren Bedeutung nicht im Spiel steht. Aktionen, deren Bedeutung oder Name unbekannt ist,
  tragen die Nummer und `unknown`.
- Skripte in Z-A: Rund 17 Prozent der Aufrufe sind vollständig benannt. Bei 68 Prozent ist die Funktion bekannt,
  nur der Name der Klasse nicht (`"unknown": "class"`). In Arceus sind alle Aufrufe benannt.
- Nicht enthalten: Kollision der Gebäude aus Quadern und Kugeln, in Z-A Personen, zu denen das Spiel keinen Raum
  nennt, und die Pokémon im Hyperraum, in Arceus das Preisgeld, die Belohnungen der Pokédex-Aufgaben und die
  Zeitpunkte der Massenausbrüche. Bei Entwicklungen in Arceus steht `number`, wo das Spiel eine zusätzliche
  Bedingung nur als Nummer nennt.
- In der Weltansicht stehen Orte so, wie sie ohne den Verlauf der Geschichte aussehen.

**Zusätzlich in Schwert und Schild**

| Daten | Ort im Spiel |
| --- | --- |
| Pokémon, Attacken, Items | `bin/pml/…` |
| Trainer | `bin/trainer/…` |
| Wilde Pokémon, Raids | `bin/archive/field/resident/data_table.gfpak` |
| Personen, Türen, Items, Auslöser | `bin/archive/field/resident/placement.gfpak` |
| Geschenke, Tausche, feste Kämpfe | `bin/script_event_data/…` |
| Händler | `bin/appli/shop/bin/shop_data.bin` |
| Skripte | `bin/script/amx/` (Pawn, 64 Bit) |
| Boden und Kollision | `bin/field/param/terrain/<Gebiet>.bin`, Formen als `.gfbcol` |

- Beide Editionen enthalten dieselben Daten. Was sich unterscheidet, trägt `edition` (`sword`, `shield`).
- Karten sind die Zonen des Spiels. Teilen sich mehrere ein Gebiet, hat es einen eigenen Eintrag, und die Zonen
  nennen es in `part_of`. Räume ohne eigenen Namen heißen nach ihrem Ort.
- `collision` nennt je Material `kind` (`floor` oder `wall`), `material`, `triangles` und `bounds`.
- Pokémon: `tutor_moves`. Die Listen dazu stehen nur im Programm (`exefs/main`). Pokémon, die das Spiel nur dem
  Namen nach kennt, haben `"in_game": false` und keine Werte.
- Attacken: `max_move_power` ist die Stärke als Dyna-Attacke.
- Items: `watts` ist der Preis in Watt, `pocket` die Tasche.
- Trainer: Ihre Pokémon haben `dynamax_level` und `gigantamax`.
- Raids stehen unter „Wilde Pokémon“ als `encounters/raid.<Prüfsumme>`. `chances_by_stars` ist die Chance je
  Sternezahl von eins bis fünf. Raid-Höhlen verweisen mit `common` und `rare` auf ihre beiden Tabellen, deren
  `rewards` und `bonus_rewards` auf die Belohnungen.
- Händler nennen in `badges`, ab wie vielen Orden es etwas gibt. Sie haben im Spiel keinen Namen.
- Skripte: Funktionen, die mindestens sechs Dateien gemeinsam haben, stehen einmal als `script/library.<Prüfsumme>`.
  Die Hälfte der Aufrufe sind Funktionen des Programms. Das Spiel kennt sie nur mit einer Prüfsumme, deshalb heißen
  sie `native_<Prüfsumme>` und tragen `"unknown": "machine_code"`. Objekte, Flags, Texte und Trainer in ihren
  Argumenten sind aufgelöst.
- Nicht enthalten: Curryrezepte und der Krambomat, das Preisgeld der Trainer, Fähigkeit und Schillern bei
  Geschenken und Tauschen.

**Zusätzlich in Let's Go Pikachu und Evoli**

| Daten | Ort im Spiel |
| --- | --- |
| Pokémon (84 Byte), Entwicklungen, Mega-Entwicklungen, Items, Attacken | `bin/pokelib/…` |
| Attacken nach Level | `bin/archive/waza_oboe.gfpak` |
| Trainer (23 Byte), Teams (40 Byte je Pokémon), Texte im Kampf | `bin/trainer/…`, `bin/trainer_msg/…` |
| Wilde Pokémon, für beide Editionen | `bin/field/param/encount/encount_data_p.bin` und `…_e.bin` |
| Personen, Türen, Items, Auslöser | `bin/archive/field/placement.gfpak` |
| Geschenke, Tausche, feste Kämpfe, Pension, Funde des Partners | `bin/script_event_data/…` |
| Händler, Pokédex, Bonbons | `bin/app/shop/shop_data.bin`, `bin/app/zukan_data/…`, `bin/poketool/heart_get/heart_get.bin` |
| Skripte | `bin/archive/script_amx.gfpak` (Pawn, 64 Bit), welches zu wem gehört in `script_id_record.bin` |
| Namen der Funktionen in den Skripten, Typentabelle | im Programm `exefs/main` |
| Boden und Kollision | `bin/field/param/terrain/<Gebiet>/terrain_data.bin`, Formen als `.gfbcol` |

- Beide Editionen enthalten dieselben Daten. Was sich unterscheidet, trägt `edition` (`pikachu`, `eevee`). Bei
  Geschenken, Tauschen, Trainern und Personen folgt das aus den Skripten, die nach der Edition fragen. Karten, Kollision und Räume
  sind aufgebaut wie in Schwert und Schild.
- Pokémon: Das Spiel enthält Werte für alle 809, aber nur 153 kommen vor (`in_game`). Fähigkeiten, `egg_moves` und `held_items` stehen im
  Spiel, haben dort aber keine Wirkung. `candy` ist das Bonbon der Familie. Die Partner-Pokémon sind Formen mit `partner`, ihre
  eigenen Attacken stehen in `tutor_moves`.
- Trainer: `awakening` sind Punkte durch Bonbons, `mega_form` die Mega-Form, die ein Pokémon im Kampf annimmt, `prize` und
  `prize_quantity` das Geschenk nach dem Sieg. `money_rate` ist der Rohwert für das Preisgeld. Meistertrainer heißen `TRID_MASTER_…`,
  auf den Karten nennt `master_of` ihr Pokémon.
- Wilde Pokémon: `overworld`, `water` und `sky` (beim Fliegen). `rare_spawn` nennt das Pokémon, das dort nur selten erscheint. Seine
  Wahrscheinlichkeit steht nicht in den Tabellen.
- Karten: `model` ist das Modell einer Person, `sight` die Sichtweite eines Trainers in Metern (aus den Werten erschlossen), `setup` das
  Skript, das die Karte aufbaut. Auslöser sind auch `object` (Automaten, Bäume zum Zerschneiden, Felsen) und `partner`, eine Stelle, an der
  das Partner-Pokémon etwas findet. `fly_points` mit `respawn` sind die Stellen, an die man nach einer Niederlage zurückkehrt. 173
  Auslöser haben keine bekannte Bedeutung (`"kind": "unknown"`).
- Skripte: `script/<Datei>.<Stelle>` ist eine Funktion. Jede Person und jedes Schild nennt genau die eigene. Alle Aufrufe tragen den Namen,
  den das Programm ihnen gibt, etwa `FlagSet` oder `ItemAdd`. `tables` sind Listen aus dem Datenteil des Skripts mit ihrer Stelle
  (`address`). Werte wie `"0x7a29438e2b197b00"` sind Prüfsummen, zu denen sich kein Name fand.
- Geschenke: Bei vier Einträgen fehlt `place`, sie kommen in keinem Skript vor. Belohnungen der Pension stehen unter `reward/day_care.…`
  je gesammelter Erfahrung.
- Nicht enthalten: die Regeln für seltene und schillernde Pokémon und für Fangserien, die Kleidung für Spielfigur und Partner,
  das Preisgeld in Pokédollar und Musik, die nur zu bestimmten Zeiten der Geschichte läuft. Vom GO Park liegen nur Karten, Texte und
  Skripte im Spiel, keine Tabelle der übertragbaren Pokémon.

**Zusätzlich in Strahlender Diamant**

Alles liegt in Unity-Bundles unter `romfs/Data/StreamingAssets/AssetAssistant`. Sie beschreiben ihre Felder selbst, der Viewer findet
Tabellen über ihren Namen.

| Daten | Ort im Spiel |
| --- | --- |
| Pokémon, Attacken, Entwicklungen, Items | `Pml/personal_masterdatas` |
| Trainer, Kampfturm, Läden | `Dpr/masterdatas` (`TrainerTable`, `TowerTrainerTable`, `ShopTable`, …) |
| Wilde Pokémon, für beide Editionen | `Dpr/scriptableobjects/gamesettings` (`FieldEncountTable_d`, `…_p`) |
| Untergrund: Räume, Pokémon, Statuen | `UnderGround/data`, `UnderGround/masterdata`, `Dpr/statueeffectdata`, `LightStone/…`, `UgFather/…` |
| Karten: Felder, Personen, Schilder, Übergänge | `Dpr/scriptableobjects/gamesettings` (`MapInfo`, Raster) und `Dpr/masterdatas` (`PlaceData_…`, `StopData_…`, `MapWarp_…`), Türen der Häuser in den Modellen unter `Environments` |
| Skripte | `Dpr/ev_script`: Listen aus Befehlsnummer und Argumenten je Sprungmarke, keine übersetzte Datei |
| Texte, alle Sprachen | `Message/…` |
| Namen der Befehle, Flags und Variablen, Typentabelle | `romfs/Data/Managed/Metadata/global-metadata.dat` |

- Das Spiel enthält die Werte beider Editionen. Was sich unterscheidet, trägt `edition` (`brilliant_diamond`, `shining_pearl`), Texte
  des Pokédex stehen in `texts_by_edition`. Bei Geschenken und Kämpfen folgt die Edition aus den Skripten.
- Karten: Ein Feld ist ein Meter, sonst gilt alles wie bei den DS-Spielen. `matrix` ist das Raster, in dem die Karte liegt: 0 ist
  Sinnoh, 1 das Großmoor, danach folgt je Raum eines. Türen tragen `"kind": "door"` und ihren Namen, `closed` heißt, dass sie zu Beginn versperrt ist.
  `berry_soil` sind Beete für Beeren, `traders` Händler im Untergrund, `pokemon_spots` und `people_spots` die Stellen, an denen dort Pokémon und Personen erscheinen.
  `music_event` steht statt `music`, wenn zum Namen des Stücks keine Aufnahme gehört.
- Wilde Pokémon: `swarm`, `poke_radar` und `game_in_second_slot` heißen wie bei den DS-Spielen. Letztere stehen noch in den Tabellen, das Spiel
  hat aber keinen zweiten Schacht. Räume des Untergrunds haben `method: underground`: `levels` nennt die Level je Zahl der Orden, `story_step` die Stufe
  der Geschichte, ab der ein Pokémon vorkommt. Was die Stufen bedeuten, steht nicht in den Tabellen.
  Bei `underground_rare` ist `chance` ein Gewicht: In acht Räumen ergeben die Werte im Spiel zusammen 105 statt 100.
- Tabelle `goods`: Waren des Untergrunds und Sammelstücke, die keine Items sind. Statuen nennen Pokémon, Größe in Feldern, Seltenheit und die Punkte, um die
  sie Typen häufiger machen, dazu Sockel, Sphären, Schätze, Sticker und Kleidung.
- Trainer des Kampfturms heißen `trainer/tower.<Nr>`. Sie haben statt `party` eine Liste `teams`.
- Läden mit `"currency": "goods"` tauschen, etwa im Untergrund und im Ramanas-Park: `pays_with` nennt, womit man zahlt. `money_rate` bei Trainern ist der Rohwert für das Preisgeld.
- Skripte: `script/<Datei>.<Marke>`. Befehle, Flags und Variablen tragen den Namen, den das Programm ihnen gibt. 88 Befehle haben im Spiel die
  Nummer −1 und bleiben ohne Namen.
- Nicht enthalten: geschenkte Pokémon, deren Art nur im Programm steht (wiederbelebte Fossilien und drei in Herzhofen), welcher Gegner im Kampfturm
  in welcher Runde kommt, Sticker auf den Bällen der Trainer, Wettbewerbe, Sendungen im Fernsehen als eigene Tabelle, Grabungsfunde nach Wahrscheinlichkeit und
  besondere Tage im Kalender. 18 Läden haben keinen Ort: das Sortiment, das alle Märkte teilen, der Untergrund, der Ramanas-Park und sechs, die kein Skript nennt.

**Zusätzlich in Pokopia**

Pokopia hat statt Kampfdaten Bewohner mit Vorlieben, Lebensräume, Rezepte und Bausätze. Fast alles liegt in `LD_C0_R.BIN` mit dem Verzeichnis
`LI_C0_R.IDX`: 12 897 Dateien ohne Namen. Der Viewer findet sie über ihren Inhalt, Texte über bekannte englische Zeilen und Tabellen über ihre
Zeilenbreite und darüber, dass ihre Werte auf vorhandene Einträge zeigen.

| Daten | Aufbau |
| --- | --- |
| Texte | Blöcke aus neun Dateien, eine je Sprache, mit gleicher Zeilenzahl. Eine Zelle nennt den Abstand zu ihrem Text |
| Items | Zeilen zu 56 Byte: Name, Kategorie, Bild, Wert und was das Item setzt (Block oder Gegenstand) |
| Rezepte | 44 Byte: Ergebnis, bis zu fünf Zutaten und deren Anzahl |
| Pokémon | 104 Byte je Bewohner: Pokédex-Zeile, Typen, Talente, Vorlieben, Geschmack, liebste Umgebung |
| Lebensräume | 16 Byte je Bestandteil, 40 Byte je Besucher mit Gewicht, Tageszeit, Wetter und Bewohner, die dafür nötig sind |
| Gegenstand → Modell | drei Tabellen hintereinander bis zum internen Namen des Modells |
| Kartenstücke | Gegenstände mit Platz und Drehung, danach je Feld die Blöcke von unten nach oben. Größe und nummerierte Stellen stehen in einer eigenen Datei |
| Gespräche | 16 Byte je Textzeile: Sprecher, Gespräch, Szene, Zeile |
| Skripte | Schritte aus Bedingungen und Befehlen, beides Nummern mit fester Zahl von Werten |

- `pokemon`: Zahl der Nationalen Zählung, Formen und besondere Bewohner als `pokemon/25.1`. `abilities` sind die Talente, `likes` die Vorlieben,
  `flavor` der Geschmack, `environment` die liebste Umgebung, `habitats` die Lebensräume.
- `characters`: alle, die etwas sagen können, mit ihrem Pokémon. Für einige gibt es mehrere Nummern.
- `habitats`: `parts` sind die Bestandteile, wie sie das Bild im Habitatdex zeigt, `group` steht für „beliebiger Tisch“ und Ähnliches. Unter `slots` ist
  `weight` das Gewicht beim Erscheinen (1300 häufig, 6 selten). `time` und `weather` fehlen, wenn es keine Bedingung gibt. Beim Wetter ist nur Regen
  gesichert, andere Werte bleiben Nummern. `needs_character` ist meist die Vorentwicklung, bei Paaren wie Plusle und Minun der Partner; wir nehmen
  an, dass er schon da sein muss.
- `goods`: die Bausätze. `quests`: Wünsche der Bewohner (`request`) und Herausforderungen (`challenge`).
- `shops`: Listen von Angeboten. Wer sie hat und womit man zahlt, steht nicht dabei. Dass `price` ein Preis ist, schließen wir aus den
  runden Beträgen. `quantity` ist die Stückzahl: Beeren und Rohstoffe kommen zu 5, 10 oder 20, Möbel und Kleidung einzeln. `weight` ist wohl das Gewicht bei
  der Auswahl, denn bei Kleidung und Accessoires ist es für teure Stücke meist kleiner.
- `value` bei Items ist ein Rohwert.
- Karten: Alle Angaben sind Meter, also Blöcke, von der nordwestlichen unteren Ecke des Stücks aus. `bounds` ist die Ausdehnung. `points` sind nummerierte Stellen, auf die Skripte zeigen, `people` alle, die ein Skript an eine
  davon stellt oder dort sucht. `place_numbers` nennt die Nummern, unter denen Skripte das Stück kennen; für die Orte 1, 3 und 6 gilt dabei ein anderer Abstand zur
  Dateinummer als für alle übrigen, was wir nur vermuten. `connections` sind Stücke, deren
  Rand sich mit mindestens 55 % gleichen Blöcken fortsetzt. `objects` und `blocks` nennen das Item oder die japanische Bezeichnung im Spiel (`inner_name`).
- Texte: `{ITEM:2340}`, `{CHARACTER:44}` und Ähnliches meinen einen festen Eintrag, er steht auch unter `mentions`. `{ITEM:lnum1}` setzt das Spiel ein.
  `{MOTION:…}`, `{FACE:…}`, `{VOICE:…}` steuern den Sprecher. Reine Hinweise für die Grammatik und Lesungen über japanischen Zeichen fallen weg.
  `used_by` bleibt bei Texten leer, eine Verbindung zu den Karten haben wir nicht gefunden.
- Skripte: `when` beginnt einen Schritt, `condition` nennt seine Bedingungen, danach folgen die Befehle. Ihre Bedeutung steht nirgends, deshalb heißen sie
  `condition_2020` und `action_2010` und tragen `unknown`. Wo ein Wert sicher ein Bewohner, Item, Wunsch oder Kartenstück ist, steht er zusätzlich als Verweis.
  `all` und `any` sind Gruppen; welche davon „alle“ meint, schließen wir aus ihrem Gebrauch.
- Nicht enthalten: Lage der Kartenstücke in der Welt, Namen, Musik, Wetter, Übergänge und Schilder der Karten, Nummern und Bilder der Lebensräume im Habitatdex,
  Baustoffe der Bausätze, Belohnungen der Wünsche, Bedeutung der meisten Befehle in Skripten, die Verbindung zwischen Gespräch und Skript.
