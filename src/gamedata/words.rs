//! German words for the names of fields and for values that are not texts of
//! the game. The files keep the English ones.

const FIELDS: &[(&str, &str)] = &[
    ("abilities", "Fähigkeiten"), ("ability", "Fähigkeit"), ("accuracy", "Genauigkeit"), ("along", "Entlang der Linie"), ("area", "Gebiet"),
    ("areas", "Gebiete"), ("attack", "Angriff"), ("attack_factors", "Wirkung im Angriff"), ("autumn", "Herbst"), ("axis", "Richtung der Bewegung"),
    ("ball_seals", "Ballsticker"), ("barriers", "Sperren zwischen Feldern"), ("base_experience", "Basis-Erfahrung"), ("battle", "Kampfart"),
    ("beauty", "Schönheit"), ("behavior", "Verhalten im Kampf"), ("berry_tree", "Beerenbaum"), ("beside", "Neben der Linie"),
    ("border_block", "Block am Rand"), ("by", "Von"), ("callbacks", "Skripte beim Laden"), ("catch_rate", "Fangrate"), ("category", "Kategorie"),
    ("chance", "Chance"), ("checks_events", "Prüft Ereignisse"), ("class", "Klasse"), ("class_number", "Nummer der Klasse"),
    ("clears_events", "Löscht Ereignisse"), ("color", "Farbe"), ("commands", "Befehle"), ("condition", "Bedingung"), ("connections", "Nachbarkarten"),
    ("copy_of", "Kopie von"), ("critical_stage", "Volltreffer-Stufe"), ("cry", "Ruf"), ("damage", "Schadensart"), ("day", "Tag"),
    ("defense", "Verteidigung"), ("depth", "Tiefe"), ("description", "Beschreibung"), ("dex", "Pokédex"), ("direction", "Richtung"),
    ("drain_percent", "KP-Raub in Prozent"), ("effect", "Effekt"), ("effect_chance", "Chance auf Effekt"), ("effort", "Fleißpunkte"),
    ("egg_groups", "Ei-Gruppen"), ("egg_moves", "Ei-Attacken"), ("elevation", "Höhenstufe"), ("encounters", "Wilde Pokémon"),
    ("environment", "Umgebung"), ("event", "Ereignis"), ("event_beaten", "Ereignis: besiegt"), ("event_hides", "Ereignis: verschwindet"),
    ("evolutions", "Entwicklungen"), ("facing", "Blickrichtung"), ("female_percent", "Weiblich in Prozent"), ("fishing_group", "Angelgruppe"),
    ("flag", "Schalter"), ("flags", "Eigenschaften"), ("flinch_chance", "Chance auf Zurückschrecken"), ("fling_power", "Stärke von Schleuder"),
    ("form", "Form"), ("form_count", "Anzahl der Formen"), ("forms", "Formen"), ("friendship", "Freundschaft"),
    ("game_in_second_slot", "Spiel im GBA-Schacht"), ("gender", "Geschlecht"), ("german", "Deutsch"), ("gives_items", "Gibt Items"),
    ("grass_tile", "Kachel für Gras"), ("group", "Gruppe"), ("group_number", "Kartengruppe"), ("growth", "Wachstum"), ("hatch_cycles", "Ei-Zyklen"),
    ("heal_percent", "Heilung in Prozent"), ("heals", "Heilt das Team"), ("height", "Höhe"), ("height_feet", "Größe (Fuß)"),
    ("height_inches", "Größe (Zoll)"), ("height_m", "Größe (m)"), ("heights", "Höhen der Felder"), ("held_effect", "Effekt beim Tragen"),
    ("held_item", "Getragenes Item"), ("held_items", "Getragene Items"), ("hidden_ability", "Versteckte Fähigkeit"),
    ("hidden_items", "Versteckte Items"), ("hidden_number", "Nummer des Verstecks"), ("hidden_objects", "Verstecktes"), ("hits", "Treffer"),
    ("hp", "KP"), ("icon", "Icon"), ("inner_name", "Interner Name"), ("internal_number", "Interne Nummer"), ("is_set", "Gesetzt"), ("item", "Item"),
    ("items", "Items"), ("iv", "DV"), ("kind", "Art"), ("knows_move", "Kennt Attacke"), ("language", "Sprache"), ("layout", "Layout"),
    ("level", "Level"), ("level_moves", "Attacken nach Level"), ("levels", "Felder mit mehreren Ebenen"), ("line", "Linie"),
    ("lines", "Texte im Kampf"), ("list", "Liste"), ("machine_moves", "TM und VM"), ("map", "Karte"), ("matrix", "Lage in der Kartenmatrix"),
    ("max_level", "bis Level"), ("method", "Methode"), ("min_level", "ab Level"), ("move", "Attacke"), ("movement", "Bewegung"),
    ("moves", "Attacken"), ("music", "Musik"), ("music_by_time", "Musik nach Zeit"), ("music_changes", "Musik wechselt mit"),
    ("music_number", "Nummer der Musik"), ("needs_flash", "Braucht Blitz"), ("needs_itemfinder", "Nur mit Itemsucher"),
    ("needs_national_dex", "Braucht Nationaldex"), ("needs_objects", "Braucht Objekte"), ("night", "Nacht"), ("note", "Hinweis"),
    ("number", "Nummer"), ("offset", "Versatz"), ("on_rail", "Auf einer Linie statt im Raster"), ("only_if_event", "Nur bei Ereignis"),
    ("parameter", "Parameter"), ("part_of", "Teil von"), ("party", "Team"), ("passable_tiles", "Begehbare Kacheln"), ("people", "Personen"),
    ("person", "Person"), ("picture", "Bild"), ("pictures", "Bilder"), ("place", "Ort"), ("pocket", "Tasche"), ("points", "Punkte"),
    ("pokemon", "Pokémon"), ("possible_maps", "Mögliche Karten"), ("power", "Stärke"), ("pp", "AP"), ("price", "Preis"), ("priority", "Priorität"),
    ("prize", "Belohnung"), ("program", "Programm"), ("quantity", "Anzahl"), ("radio", "Radiosender"), ("range", "Bereich"), ("rarity", "Seltenheit"),
    ("rate", "Häufigkeit"), ("rate_value", "Häufigkeit (Rohwert)"), ("read_facing", "Lesbar von"), ("region", "Region"),
    ("replaces_slots", "Ersetzt Plätze"), ("reward", "Preisgeld"), ("safari_flee_rate", "Fluchtrate (Safari)"), ("scene", "Szene"),
    ("scenes", "Szenen"), ("script", "Skript"), ("scripts", "Skripte"), ("season", "Jahreszeit"), ("second_tileset", "Zweites Tileset"),
    ("secondary", "Zusatz"), ("secret_base", "Geheimbasis"), ("sees_all_directions", "Sieht in alle Richtungen"), ("sells", "Verkauft"),
    ("service", "Dienst"), ("set_by_program", "Ziel vom Programm bestimmt"), ("sets_events", "Setzt Ereignisse"), ("side", "Seite"),
    ("sight", "Sichtweite"), ("signs", "Schilder"), ("slots", "Pokémon"), ("special", "Spezial"), ("special_attack", "Spezial-Angriff"),
    ("special_defense", "Spezial-Verteidigung"), ("special_sprite", "Besonderes Sprite"), ("speed", "Initiative"), ("spring", "Frühling"),
    ("sprite", "Sprite"), ("sprite_number", "Nummer des Sprites"), ("sprite_size", "Größe des Sprites"), ("stages", "Stufen"),
    ("stands_on", "Untergrund"), ("starts_battles", "Beginnt Kämpfe"), ("stat", "Wert"), ("stat_changes", "Statusveränderungen"),
    ("stats", "Basiswerte"), ("summer", "Sommer"), ("swarm", "Schwarm"), ("target", "Ziel"), ("teaches", "Lehrt"), ("text", "Text"),
    ("text_after", "Text danach"), ("text_beaten", "Text bei Niederlage"), ("text_before", "Text davor"), ("text_player_lost", "Text bei Sieg"),
    ("texts", "Texte"), ("tileset", "Tileset"), ("time", "Tageszeit"), ("times", "Tageszeiten"), ("to", "Wird zu"),
    ("to_last_map", "Zurück zur letzten Karte"), ("to_map", "Zielkarte"), ("to_warp", "Zielwarp"), ("to_x", "Ziel x"), ("to_y", "Ziel y"),
    ("trainer", "Trainer"), ("translated", "Übersetzt"), ("tree", "Baum"), ("triggers", "Auslöser"), ("tutor_moves", "Attacken-Lehrer"),
    ("type", "Typ"), ("types", "Typen"), ("unknown_commands", "Unbekannte Befehle"), ("unused_map_number", "Nicht vorhandene Karte"),
    ("use_in_battle", "Im Kampf nutzbar"), ("use_in_field", "Unterwegs nutzbar"), ("used_by", "Verwendet von"), ("value", "Wert"),
    ("variable", "Variable"), ("warps", "Warps"), ("weather", "Wetter"), ("weight", "Gewicht"), ("weight_kg", "Gewicht (kg)"),
    ("weight_pounds", "Gewicht (Pfund)"), ("when", "Wann"), ("width", "Breite"), ("wild_pokemon", "Wilde Pokémon"), ("winter", "Winter"),
    ("with", "Mit"), ("x", "x"), ("y", "y"),
];

const VALUES: &[(&str, &str)] = &[
    ("after", "nach dem Kampf"), ("all", "alle"), ("ally", "Partner"), ("any", "beliebig"),
    ("area_can_be_placed_freely", "Das Gebiet lässt sich frei legen"), ("ash", "Asche"), ("attack_above_defense", "Angriff höher als Verteidigung"),
    ("attack_below_defense", "Angriff niedriger als Verteidigung"), ("attack_equals_defense", "Angriff gleich Verteidigung"), ("autumn", "Herbst"),
    ("balls", "Bälle"), ("battle_items", "Kampf-Items"), ("beaten", "bei Niederlage"), ("beauty", "Schönheit"), ("before", "vor dem Kampf"),
    ("berries", "Beeren"), ("berry_soil", "Beerenbeet"), ("blizzard", "Blizzard"), ("blocked", "blockiert"), ("both_foes", "beide Gegner"),
    ("bug_contest", "Käferturnier"), ("cave", "Höhle"), ("charge", "lädt auf"), ("chosen", "zuvor gewählt"), ("city", "Großstadt"), ("clear", "klar"),
    ("cloudy", "bewölkt"), ("common", "häufig"), ("contact", "Berührung"), ("counter", "Theke"), ("cut_tree", "Baum (Zerschneider)"),
    ("daily_grass", "Gras (täglich wechselnd)"), ("dark", "dunkel"), ("dark_grass", "dunkles Gras"), ("day", "Tag"), ("deep_fog", "dichter Nebel"),
    ("deep_sand", "tiefer Sand"), ("deep_snow", "tiefer Schnee"), ("defrost", "taut auf"), ("depends", "je nach Attacke"),
    ("distance", "trifft entfernte Ziele"), ("dive", "Tauchen"), ("door", "Tür"), ("double", "Doppelkampf"), ("down", "unten"),
    ("downpour", "Platzregen"), ("drought", "Dürre"), ("dungeon", "Dungeon"), ("east", "Osten"), ("electric_field", "in einem Magnetfeld"),
    ("emerald", "Smaragd"), ("emerge", "Auftauchen"), ("erratic", "unregelmäßig"), ("fast", "schnell"), ("female", "weiblich"),
    ("field", "ganzes Feld"), ("firered", "Feuerrot"), ("first_after", "erster Trainer: nach dem Kampf"),
    ("first_beaten", "erster Trainer: bei Niederlage"), ("first_before", "erster Trainer: vor dem Kampf"),
    ("first_needs_two_pokemon", "erster Trainer: man hat nur ein Pokémon"), ("first_rematch", "erster Trainer: Revanche"), ("fishing", "Angeln"),
    ("fluctuating", "schwankend"), ("foes_and_ally", "Gegner und Partner"), ("foes_field", "Feld der Gegner"), ("fog", "Nebel"), ("free", "frei"),
    ("free_place_in_party", "Platz im Team"), ("friendship", "Freundschaft"), ("gate", "Durchgang"), ("good_rod", "Profiangel"), ("grass", "Gras"),
    ("gravity", "von Erdanziehung verhindert"), ("hail", "Hagel"), ("headbutt", "Kopfnuss"), ("headbutt_rare", "Kopfnuss (seltene Bäume)"),
    ("heal", "heilt"), ("heavy_rain", "starker Regen"), ("heavy_snow", "starker Schneefall"), ("hidden_grotto", "Versteckte Lichtung"),
    ("hoenn", "Hoenn"), ("honey_tree", "Honigbaum"), ("horizontal", "waagerecht"), ("ice", "Eis"), ("ice_rock", "an einem vereisten Felsen"),
    ("ignores_substitute", "umgeht Delegator"), ("indoor", "Innenraum"), ("item", "Item"), ("items", "Items"), ("johto", "Johto"), ("kanto", "Kanto"),
    ("key_items", "Basis-Items"), ("kings_rock", "King-Stein"), ("last_pokemon", "letztes Pokémon"),
    ("last_pokemon_weak", "letztes Pokémon fast besiegt"), ("leafgreen", "Blattgrün"), ("ledge_down", "Kante nach unten"),
    ("ledge_left", "Kante nach links"), ("ledge_right", "Kante nach rechts"), ("ledge_up", "Kante nach oben"), ("left", "links"), ("level", "Level"),
    ("list_depends_on_day_and_national_dex", "Die Liste hängt vom Tag und vom Nationaldex ab"), ("machine_code", "Maschinencode"),
    ("machines", "TM und VM"), ("magic_coat", "Magiemantel"), ("mail", "Briefe"), ("male", "männlich"), ("map_change", "beim Kartenwechsel"),
    ("map_load", "beim Laden der Karte"), ("marsh", "Sumpf"), ("medicine", "Medizin"), ("medium_fast", "mittelschnell"),
    ("medium_slow", "mittellangsam"), ("mirror_move", "Spiegeltrick"), ("morning", "Morgen"), ("moss_rock", "an einem bemoosten Felsen"),
    ("night", "Nacht"), ("ninjask", "zusammen mit Ninjask"), ("none", "keine"), ("north", "Norden"), ("ocean_route", "Seeroute"),
    ("old_rod", "Angel"), ("one_list_for_all_trees", "Eine Liste für alle Bäume"),
    ("one_of_them_each_day_in_each_area", "Jeden Tag eines davon in jedem Gebiet"),
    ("one_or_two_of_them_each_day", "Jeden Tag eines oder zwei davon"), ("outside", "andere Karte"), ("physical", "physisch"), ("place", "Ort"),
    ("player", "Spieler"), ("player_lost", "bei Sieg des Trainers"), ("poke_radar", "Pokéradar"), ("pokemon_center", "Pokémon-Center"),
    ("protect", "Schutzschild"), ("punch", "Schlag"), ("rain", "Regen"), ("random", "zufällig"), ("rare", "selten"),
    ("recharge", "muss sich aufladen"), ("rematch", "Revanche"), ("returning", "bei der Rückkehr"), ("right", "rechts"),
    ("rippling_water", "bewegtes Wasser"), ("rising_rocks", "aufsteigende Felsen"), ("rock_climb", "Kraxler"), ("rock_smash", "Zertrümmerer"),
    ("rotation", "Reihumkampf"), ("route", "Route"), ("ruby", "Rubin"), ("rustling_grass", "raschelndes Gras"), ("sandstorm", "Sandsturm"),
    ("sapphire", "Saphir"), ("script", "Skriptsprache"), ("second_after", "zweiter Trainer: nach dem Kampf"),
    ("second_beaten", "zweiter Trainer: bei Niederlage"), ("second_before", "zweiter Trainer: vor dem Kampf"),
    ("second_needs_two_pokemon", "zweiter Trainer: man hat nur ein Pokémon"), ("second_rematch", "zweiter Trainer: Revanche"),
    ("secret_base", "Geheimbasis"), ("selected", "ausgewähltes Ziel"), ("selected_foe", "gewählter Gegner"), ("shade", "schattig"),
    ("single", "Einzelkampf"), ("sinnoh", "Sinnoh"), ("slow", "langsam"), ("snatch", "Übernahme"), ("snow", "Schnee"), ("sound", "Laut"),
    ("south", "Süden"), ("special", "speziell"), ("spring", "Frühling"), ("stack", "Ergebnis der Vergleiche"), ("status", "Status"),
    ("stay", "bleibt stehen"), ("still", "bleibt stehen"), ("summer", "Sommer"), ("sunny", "sonnig"), ("sunny_clouds", "sonnig mit Wolken"),
    ("super_rod", "Superangel"), ("super_rod_rippling_water", "Superangel (bewegtes Wasser)"), ("tall_grass", "hohes Gras"),
    ("thunderstorm", "Gewitter"), ("town", "Stadt"), ("trade", "Tausch"), ("trainer", "Trainer"), ("triple", "Dreierkampf"),
    ("uncommon", "ungewöhnlich"), ("underground", "Untergrund"), ("underwater", "Unter Wasser"), ("up", "oben"), ("user", "Anwender"),
    ("user_field", "eigenes Feld"), ("user_or_ally", "Anwender oder Partner"), ("user_or_selected", "Anwender oder Ziel"),
    ("user_team", "eigenes Team"), ("vertical", "senkrecht"), ("volcanic_ash", "Vulkanasche"), ("walk", "läuft umher"), ("wander", "läuft umher"),
    ("water", "Wasser"), ("waterfall", "Wasserfall"), ("west", "Westen"), ("whirlpool", "Strudel"), ("winter", "Winter"),
];

fn find(list: &[(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    list.binary_search_by(|e| e.0.cmp(key)).ok().map(|i| list[i].1)
}

/// "Fangrate" for "catch_rate". Unknown ones stay readable.
pub fn field(key: &str) -> String {
    find(FIELDS, key).map_or_else(|| key.replace('_', " "), str::to_owned)
}

/// "Osten" for "east"
pub fn value(word: &str) -> String {
    find(VALUES, word).map_or_else(|| word.replace('_', " "), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_sorted_for_the_search() {
        for list in [FIELDS, VALUES] {
            if let Some(w) = list.windows(2).find(|w| w[0].0 >= w[1].0) {
                panic!("{:?}", w);
            }
        }
        assert_eq!((field("catch_rate"), field("new_field"), value("east")), ("Fangrate".into(), "new field".into(), "Osten".into()));
    }
}
