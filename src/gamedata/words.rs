//! German words for the names of fields and for values that are not texts of
//! the game. The files keep the English ones.

const FIELDS: &[(&str, &str)] = &[
    ("abilities", "Fähigkeiten"), ("ability", "Fähigkeit"), ("accuracy", "Genauigkeit"), ("areas", "Gebiete"), ("attack", "Angriff"),
    ("attack_factors", "Wirkung im Angriff"), ("axis", "Richtung der Bewegung"), ("barriers", "Sperren zwischen Feldern"),
    ("base_experience", "Basis-Erfahrung"), ("battle", "Kampfart"), ("beauty", "Schönheit"), ("berry_tree", "Beerenbaum"),
    ("border_block", "Block am Rand"), ("by", "Von"), ("callbacks", "Skripte beim Laden"), ("catch_rate", "Fangrate"), ("category", "Kategorie"),
    ("chance", "Chance"), ("checks_events", "Prüft Ereignisse"), ("class", "Klasse"), ("class_number", "Nummer der Klasse"),
    ("clears_events", "Löscht Ereignisse"), ("color", "Farbe"), ("commands", "Befehle"), ("condition", "Bedingung"), ("connections", "Nachbarkarten"),
    ("copy_of", "Kopie von"), ("cry", "Ruf"), ("damage", "Schadensart"), ("defense", "Verteidigung"), ("description", "Beschreibung"),
    ("dex", "Pokédex"), ("direction", "Richtung"), ("effect", "Effekt"), ("effect_chance", "Chance auf Effekt"), ("effort", "Fleißpunkte"),
    ("egg_groups", "Ei-Gruppen"), ("egg_moves", "Ei-Attacken"), ("elevation", "Höhenstufe"), ("encounters", "Wilde Pokémon"),
    ("environment", "Umgebung"), ("event", "Ereignis"), ("event_beaten", "Ereignis: besiegt"), ("event_hides", "Ereignis: verschwindet"),
    ("evolutions", "Entwicklungen"), ("facing", "Blickrichtung"), ("female_percent", "Weiblich in Prozent"), ("fishing_group", "Angelgruppe"),
    ("flag", "Schalter"), ("flags", "Eigenschaften"), ("form", "Form"), ("forms", "Formen"), ("friendship", "Freundschaft"), ("german", "Deutsch"),
    ("gives_items", "Gibt Items"), ("grass_tile", "Kachel für Gras"), ("group", "Gruppe"), ("group_number", "Kartengruppe"), ("growth", "Wachstum"),
    ("hatch_cycles", "Ei-Zyklen"), ("height", "Höhe"), ("height_feet", "Größe (Fuß)"), ("height_inches", "Größe (Zoll)"), ("height_m", "Größe (m)"),
    ("held_effect", "Effekt beim Tragen"), ("held_items", "Getragene Items"), ("hidden_items", "Versteckte Items"),
    ("hidden_number", "Nummer des Verstecks"), ("hidden_objects", "Verstecktes"), ("hp", "KP"), ("icon", "Icon"),
    ("internal_number", "Interne Nummer"), ("is_set", "Gesetzt"), ("item", "Item"), ("items", "Items"), ("iv", "DV"), ("kind", "Art"),
    ("language", "Sprache"), ("layout", "Layout"), ("level", "Level"), ("level_moves", "Attacken nach Level"), ("machine_moves", "TM und VM"),
    ("map", "Karte"), ("max_level", "bis Level"), ("method", "Methode"), ("min_level", "ab Level"), ("move", "Attacke"), ("movement", "Bewegung"),
    ("moves", "Attacken"), ("music", "Musik"), ("music_changes", "Musik wechselt mit"), ("music_number", "Nummer der Musik"),
    ("needs_flash", "Braucht Blitz"), ("needs_itemfinder", "Nur mit Itemsucher"), ("number", "Nummer"), ("offset", "Versatz"),
    ("only_if_event", "Nur bei Ereignis"), ("parameter", "Parameter"), ("party", "Team"), ("passable_tiles", "Begehbare Kacheln"),
    ("people", "Personen"), ("person", "Person"), ("picture", "Bild"), ("pictures", "Bilder"), ("pocket", "Tasche"), ("pokemon", "Pokémon"),
    ("possible_maps", "Mögliche Karten"), ("power", "Stärke"), ("pp", "AP"), ("price", "Preis"), ("priority", "Priorität"), ("program", "Programm"),
    ("quantity", "Anzahl"), ("range", "Bereich"), ("rate", "Häufigkeit"), ("rate_value", "Häufigkeit (Rohwert)"), ("read_facing", "Lesbar von"),
    ("reward", "Preisgeld"), ("safari_flee_rate", "Fluchtrate (Safari)"), ("scene", "Szene"), ("scenes", "Szenen"), ("script", "Skript"),
    ("scripts", "Skripte"), ("second_tileset", "Zweites Tileset"), ("secondary", "Zusatz"), ("secret_base", "Geheimbasis"),
    ("sees_all_directions", "Sieht in alle Richtungen"), ("sells", "Verkauft"), ("service", "Dienst"),
    ("set_by_program", "Ziel vom Programm bestimmt"), ("sets_events", "Setzt Ereignisse"), ("side", "Seite"), ("sight", "Sichtweite"),
    ("signs", "Schilder"), ("slots", "Pokémon"), ("special", "Spezial"), ("special_attack", "Spezial-Angriff"),
    ("special_defense", "Spezial-Verteidigung"), ("special_sprite", "Besonderes Sprite"), ("speed", "Initiative"), ("sprite", "Sprite"),
    ("sprite_size", "Größe des Sprites"), ("stands_on", "Untergrund"), ("starts_battles", "Beginnt Kämpfe"), ("stats", "Basiswerte"),
    ("swarm", "Schwarm"), ("target", "Ziel"), ("teaches", "Lehrt"), ("text", "Text"), ("text_after", "Text danach"),
    ("text_beaten", "Text bei Niederlage"), ("text_before", "Text davor"), ("text_player_lost", "Text bei Sieg"), ("texts", "Texte"),
    ("tileset", "Tileset"), ("time", "Tageszeit"), ("times", "Tageszeiten"), ("to", "Wird zu"), ("to_last_map", "Zurück zur letzten Karte"),
    ("to_map", "Zielkarte"), ("to_warp", "Zielwarp"), ("to_x", "Ziel x"), ("to_y", "Ziel y"), ("trainer", "Trainer"), ("translated", "Übersetzt"),
    ("triggers", "Auslöser"), ("tutor_moves", "Attacken-Lehrer"), ("type", "Typ"), ("types", "Typen"),
    ("unused_map_number", "Nicht vorhandene Karte"), ("use_in_battle", "Im Kampf nutzbar"), ("use_in_field", "Unterwegs nutzbar"),
    ("used_by", "Verwendet von"), ("value", "Wert"), ("variable", "Variable"), ("warps", "Warps"), ("weather", "Wetter"),
    ("weight_kg", "Gewicht (kg)"), ("weight_pounds", "Gewicht (Pfund)"), ("when", "Wann"), ("width", "Breite"), ("wild_pokemon", "Wilde Pokémon"),
];

const VALUES: &[(&str, &str)] = &[
    ("any", "beliebig"), ("balls", "Bälle"), ("berries", "Beeren"), ("blocked", "blockiert"), ("both_foes", "beide Gegner"), ("cave", "Höhle"),
    ("chosen", "zuvor gewählt"), ("city", "Großstadt"), ("contact", "Berührung"), ("counter", "Theke"), ("cut_tree", "Baum (Zerschneider)"),
    ("day", "Tag"), ("depends", "je nach Attacke"), ("dive", "Tauchen"), ("door", "Tür"), ("double", "Doppelkampf"), ("down", "unten"),
    ("downpour", "Platzregen"), ("drought", "Dürre"), ("dungeon", "Dungeon"), ("east", "Osten"), ("emerge", "Auftauchen"), ("fast", "schnell"),
    ("foes_and_ally", "Gegner und Partner"), ("foes_field", "Feld der Gegner"), ("fog", "Nebel"), ("free", "frei"), ("friendship", "Freundschaft"),
    ("gate", "Durchgang"), ("good_rod", "Profiangel"), ("grass", "Gras"), ("headbutt", "Kopfnuss"), ("headbutt_rare", "Kopfnuss (seltene Bäume)"),
    ("horizontal", "waagerecht"), ("ice", "Eis"), ("indoor", "Innenraum"), ("item", "Item"), ("key_items", "Basis-Items"),
    ("kings_rock", "King-Stein"), ("ledge_down", "Kante nach unten"), ("ledge_left", "Kante nach links"), ("ledge_right", "Kante nach rechts"),
    ("ledge_up", "Kante nach oben"), ("left", "links"), ("level", "Level"), ("machine_code", "Maschinencode"), ("machines", "TM und VM"),
    ("magic_coat", "Magiemantel"), ("medium_fast", "mittelschnell"), ("medium_slow", "mittellangsam"), ("mirror_move", "Spiegeltrick"),
    ("morning", "Morgen"), ("night", "Nacht"), ("none", "keine"), ("north", "Norden"), ("ocean_route", "Seeroute"), ("old_rod", "Angel"),
    ("physical", "physisch"), ("player", "Spieler"), ("protect", "Schutzschild"), ("rain", "Regen"), ("random", "zufällig"), ("right", "rechts"),
    ("rock_smash", "Zertrümmerer"), ("route", "Route"), ("sandstorm", "Sandsturm"), ("script", "Skriptsprache"), ("secret_base", "Geheimbasis"),
    ("selected", "ausgewähltes Ziel"), ("shade", "schattig"), ("single", "Einzelkampf"), ("slow", "langsam"), ("snatch", "Übernahme"),
    ("snow", "Schnee"), ("south", "Süden"), ("special", "speziell"), ("status", "Status"), ("stay", "bleibt stehen"), ("still", "bleibt stehen"),
    ("sunny", "sonnig"), ("sunny_clouds", "sonnig mit Wolken"), ("super_rod", "Superangel"), ("tall_grass", "hohes Gras"),
    ("thunderstorm", "Gewitter"), ("town", "Stadt"), ("trade", "Tausch"), ("underwater", "Unter Wasser"), ("up", "oben"), ("user", "Anwender"),
    ("user_or_selected", "Anwender oder Ziel"), ("vertical", "senkrecht"), ("volcanic_ash", "Vulkanasche"), ("walk", "läuft umher"),
    ("wander", "läuft umher"), ("water", "Wasser"), ("waterfall", "Wasserfall"), ("west", "Westen"), ("whirlpool", "Strudel"),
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
