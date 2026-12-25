//! Chaos Mod: el chat vota efectos en GTA San Andreas y Red Dead Redemption 2.
//! Port de `app/chaos.py` y `app/chaos_levels.py`.
//!
//! GTA SA: el mod del juego se conecta a un WebSocket local que abre la app.
//! RDR2: el mod abre el servidor y la app se conecta. El motor no sabe quién abrió la conexión:
//! deja lo que hay que mandar en `take_outgoing` y recibe lo que llega con `on_game_message`.

pub mod link;

use crate::alerts::Alert;
use crate::events::ChatMessage;
use crate::sync::LockExt as _;
use rand::rngs::StdRng;
use rand::seq::{IndexedRandom as _, SliceRandom as _};
use rand::{Rng as _, SeedableRng as _};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const SEVERITIES: [(&str, &str, i64); 4] = [("suave", "Suave", 60), ("normal", "Normal", 45), ("fuerte", "Fuerte", 30), ("extremo", "Extremo", 20)];
pub const RARITIES: [(&str, &str, u32); 3] = [("comun", "Común", 10), ("raro", "Raro", 3), ("muy_raro", "Muy raro", 1)];
pub const META_EFFECTS: [(&str, &str, &str); 5] = [
    ("meta_hidden", "Votos ocultos", "La próxima votación no muestra los votos hasta que termina"),
    ("meta_inverse", "Gana el menos votado", "En la próxima votación gana la opción con menos votos"),
    ("meta_double", "Doble caos", "En la próxima votación ganan las dos opciones más votadas"),
    ("meta_lightning", "Votación relámpago", "La próxima votación dura 10 segundos"),
    ("meta_triple", "Triple caos", "Salen tres efectos al azar en el momento"),
];
pub const EVENT_TYPES: [(&str, &str); 8] = [("follow", "Follow"), ("sub", "Sub"), ("resub", "Resub"), ("gift", "Subs regaladas"), ("tiktok_gift", "Regalos de TikTok"), ("bits", "Bits"), ("donation", "Donación"), ("raid", "Raid")];
pub const EVENT_ACTIONS: [(&str, &str); 5] = [("none", "Nada"), ("suave", "Efecto suave"), ("random", "Efecto al azar"), ("heavy", "Efecto heavy"), ("rapid_fire", "Fuego rápido")];
pub const MOD_DRAWING_KEYS: [(&str, &str); 3] = [
    ("DrawRemainingTimeBar", "Barra de tiempo arriba de todo"),
    ("DrawVotesOnTop", "Votación arriba (abajo se pisa con los subtítulos)"),
    ("RainbowColors", "Colores arcoíris"),
];
pub const GAMES: [(&str, &str); 2] = [("sa", "GTA San Andreas"), ("rdr2", "Red Dead Redemption 2")];

const VOTE_UNDETERMINED: i64 = -1;
const LIGHTNING_SECONDS: i64 = 10;
const EMPTY_EFFECT_ID: &str = "effect__generic_empty";
const EVENT_QUEUE_MAX: usize = 10;
/// En modo de una fase, cuánto queda a la vista el ganador antes de la votación siguiente.
const RESULT_SECONDS: i64 = 3;
/// La versión de PROTOCOL.md (mod de RDR2) que entiende la app.
const MOD_PROTOCOL: i64 = 1;
const MAX_CHATTERS: usize = 60;
const RAPID_FIRE_COOLDOWN: i64 = 15;

const SA_RAPID_EXCLUDED: [&str; 10] = ["effect_freefall", "rotat", "size", "t_pose", "spawn", "vehicle", "teleport", "model", "cutscene", "weather"];
const RDR2_RAPID_EXCLUDED: [&str; 24] = [
    "spawn", "tp_", "teleport", "skin", "body_swap", "alt_tab", "sleep", "intro", "kidnap", "bankruptcy", "remove_all_weapons", "no_ammo", "to_the_stars", "doomsday", "rain", "honor",
    "most_wanted", "ignite_player", "camera", "first_person", "gamespeed", "disable_", "weather", "time",
];
const RDR2_RAPID_EXCLUDED_MORE: [&str; 2] = ["outfit", "clothes"];

const SUAVE: &str = "beach_theme country_traffic funhouse_theme ninja_theme always_midnight stop_game_clock timelapse all_taxis_have_nitro black_traffic pink_traffic pride_traffic elvis_is_everywhere lock_respect_at_max lock_sex_appeal_at_max never_get_hungry faster_clock backwards_clock all_green_lights cheap_cars expensive_cars custom_vehicle_spawns low_lod_vehicles all_vehicles_alarmy high_pitched_audio pitch_shifter radar_zoom_small radar_zoom_large scott_the_woz action_figures big_butts big_heads long_necks head_peds dont_lose_your_head cough_player cough_everyone rotating_peds t_pose_peds rainbow_peds ped_wallhack ped_rotation_backwards ped_rotation_flipped ped_rotation_continuous_x ped_rotation_continuous_y ped_rotation_continuous_z ped_size_tiny ped_size_large ped_size_super_tiny font_comic_sans font_mario_64 font_yakuza textures_its_morbin_time textures_counter_strike_source textures_custom buttsbot cj101 deforestation mist night_vision thermal_vision underwater_view very_big_font_scale too_much_information shuffle_blips add_random_blips fps_60 nothing _generic_empty ring_ring annoying_phone_calls mate corte_de_luz object_rotation_backwards object_rotation_flipped object_rotation_continuous_x object_rotation_continuous_y object_rotation_continuous_z object_size_tiny object_size_large object_size_wide object_size_super_wide object_size_tall object_size_long object_size_paper_thin object_size_flat vehicle_size_tiny vehicle_size_super_tiny vehicle_size_large vehicle_size_wide vehicle_size_super_wide vehicle_size_tall vehicle_size_long vehicle_size_paper_thin vehicle_size_flat infinite_health_player max_driving_skills max_lung_capacity max_muscle max_stamina mega_punch mega_jump hitman_level_for_all_weapons fat_player skinny_player infinite_ammo infinite_oxygen weapon_aiming_while_driving huge_bunny_hop all_cars_have_nitro the_flash walk_on_water never_wanted dual_wield_weapons increase_shooting_rate auto_collect_pickups unflippable_vehicles honk_boost explosive_bullets fire_bullets one_hit_ko_everyone disarm_all_npcs remove_everyones_weapons recruit_anyone_ak47 recruit_anyone_rockets recruit_anyone_9mm recruit_anyone_desert_eagle recruit_anyone_super_shotgun recruit_anyone_minigun recruit_anyone_spray where_is_everybody ghost_town";
const FUERTE: &str = "riot_mode gangs_control_the_streets everyone_armed gang_members_everywhere cops_everywhere give_npcs_an_rpg aggressive_drivers always_wanted respect_the_law freeze_wanted_level inverted_controls delayed_controls drunk_player blind tunnel_vision upside_down_screen mirrored_screen experience_the_lag quadruple_game_speed double_gravity quadruple_gravity inverted_gravity zero_gravity earthquake very_strong_wind oil_on_roads set_everyone_on_fire spawn_fire_around_player the_firing_circus oh_hey_tanks forced_shooting forced_aiming forced_look_behind lock_mouse disable_one_movement_key pedal_to_the_metal minimum_speed lock_player_inside_vehicle to_drive_or_not_to_drive swap_vehicles_on_impact beyblade carmageddon smash_n_boom cars_float_away_when_hit your_car_floats_away_when_hit deadly_bullets_quad_dmg_everyone everybody_bleed_now disable_healing disable_aiming disable_shooting no_shooting_allowed pacifist disable_jumping shaky_hands weapon_recoil gun_game weapon_roulette super_low_fov quake_fov zooming_fov cinematic_vehicle_camera vehicle_bumper_camera low_draw_distance instantly_hungry quick_sprunk_stop wasd_cheats superhot no_need_to_hurry its_rewind_time the_mirror_dimension mirrored_world freeze_vehicle steer_bias_left steer_bias_right swap_steering_axle insane_handling invert_vehicle_speed force_vehicle_mouse_steering to_the_left_to_the_right turn_vehicles_around ghost_rider pop_tires_of_all_vehicles honk_vehicle quintuple_timer_speed forceful_explosions invisible_fire invisible_vehicles wheels_only_please no_tasks_allowed portal_guns dvd_screensaver screensaver_hud piquete";
const EXTREMO: &str = "one_hit_ko one_percent_death water_is_lava acid_rain galaxy_note_7 swim_like_tommy disable_swimming walk_off random_inputs fps_15 pausing insane_gravity vehicle_one_hit_ko wanted_level_six_stars anti_health_armor_money lets_take_a_break fake_crash";
const MUY_RARO: &str = "death get_wasted get_busted one_percent_death reload_autosave fail_current_mission pass_current_mission clear_all_garages void_warp teleport_to_liberty_city teleport_to_zero fake_crash anti_health_armor_money bankrupt lets_take_a_break roll_credits";
const RARO: &str = "one_hit_ko water_is_lava acid_rain galaxy_note_7 swim_like_tommy disable_swimming walk_off random_inputs fps_15 pausing insane_gravity vehicle_one_hit_ko wanted_level_six_stars explode_all_cars struck_by_truck delete_all_vehicles random_teleport freefall millionaire health_armor_money infinite_health_player colectivo walk_on_water give_minigun give_rocket_launcher weapon_set_3 weapon_set_4 carmageddon oh_hey_tanks";
const INSTANT: &str = "death get_jetpack explode_all_cars fail_current_mission fake_pass_current_mission pass_current_mission bankrupt fake_teleport freefall get_busted get_busted_fake get_wasted_fake get_wasted millionaire random_outfit random_teleport struck_by_truck switch_to_unarmed ir_con_repolz teleport_to_liberty_city teleport_to_marker teleport_to_zero void_warp random_stunt_jump clear_all_garages delete_all_vehicles delete_vehicle explode_random_vehicle autosave quicksave spawn_vehicle teleport _generic_empty dolar_blue colectivo";
const SUAVE_HINTS: [&str; 7] = ["size_", "rotation_", "font_", "textures_", "_theme", "_traffic", "radar_"];

const CATEGORY_RULES: [(&str, &[&str]); 6] = [
    ("Salud y estadísticas", &["health", "salud", "vida", "armor", "armadura", "pulmonar", "musculatura", "resistencia", "lung", "muscle", "stamina", "fat", "skinny", "hungry", "hambre", "curar", "healing"]),
    ("Armas", &["weapon", "arma", "munición", "lanza", "ak47", "ak-47", "uzi", "francotirador", "sniper", "escopeta", "shotgun", "pistol", "minigun", "grenade", "granada", "chainsaw", "parachute", "bullet", "rpg", "bate", "cuchillo", "m4"]),
    ("Vehículos", &["vehicle", "auto", "conducir", "tráfico", "coche", "taxi", "nitro", "boat", "car", "wheel", "bicycle", "bicicleta", "drive", "manejo"]),
    ("Spawns", &["spawn", "generar", "aparece"]),
    ("Teletransportes", &["teleport", "ir a", "teletransportar", "ir con"]),
    ("Clima y tiempo", &["weather", "tiempo", "clima", "medianoche", "reloj", "gravedad", "velocidad", "midnight", "speed", "clock", "timelapse", "gravity"]),
];

pub fn default_settings() -> Value {
    let types: serde_json::Map<String, Value> = [("follow", "none", 0), ("sub", "random", 0), ("resub", "random", 0), ("gift", "heavy", 5), ("tiktok_gift", "heavy", 5), ("bits", "random", 100), ("donation", "random", 0), ("raid", "rapid_fire", 5)]
        .iter()
        .map(|(key, action, min)| (key.to_string(), json!({ "action": action, "min": min })))
        .collect();
    json!({
        "game": "sa", "rdr2": { "port": 9149, "effect_overrides": {}, "disabled_effects": null },
        "port": 42069, "interval": 30, "vote_window": 15, "two_phase": false,
        "severity_seconds": { "suave": 60, "normal": 45, "fuerte": 30, "extremo": 20 },
        "effect_overrides": {}, "no_repeat_rounds": 4, "vote_mode": "most", "meta_chance": 15, "meta_disabled": [],
        "events": { "enabled": true, "gap": 8, "types": types },
        "vote_source": "app", "game_voting": true,
        "overlay": { "style": "lacquer", "position": "bottom", "show_effects": true },
        "platforms": { "kick": true, "tiktok": true, "twitch": true, "youtube": true },
        "rapid_fire_reward": "Rapid Fire", "rapid_fire_seconds": 15, "disabled_effects": null, "mod_config_path": ""
    })
}

fn short_id(id: &str) -> &str {
    id.strip_prefix("effect_").unwrap_or(id)
}

fn listed(block: &str, id: &str) -> bool {
    block.split_whitespace().any(|w| w == id)
}

pub fn default_severity(id: &str) -> &'static str {
    let sid = short_id(id);
    if listed(EXTREMO, sid) {
        "extremo"
    } else if listed(FUERTE, sid) {
        "fuerte"
    } else if listed(SUAVE, sid) || SUAVE_HINTS.iter().any(|h| sid.contains(h)) {
        "suave"
    } else {
        "normal"
    }
}

pub fn default_rarity(id: &str) -> &'static str {
    let sid = short_id(id);
    if listed(MUY_RARO, sid) {
        "muy_raro"
    } else if listed(RARO, sid) {
        "raro"
    } else {
        "comun"
    }
}

pub fn is_instant_id(id: &str) -> bool {
    listed(INSTANT, short_id(id))
}

pub fn severity_name(key: &str) -> &'static str {
    SEVERITIES.iter().find(|(k, _, _)| *k == key).map_or("Normal", |(_, name, _)| name)
}

pub fn rarity_name(key: &str) -> &'static str {
    RARITIES.iter().find(|(k, _, _)| *k == key).map_or("Común", |(_, name, _)| name)
}

fn rarity_weight(key: &str) -> u32 {
    RARITIES.iter().find(|(k, _, _)| *k == key).map_or(10, |(_, _, weight)| *weight)
}

pub fn phase_name(phase: &str) -> &'static str {
    match phase {
        "voting" => "Votación",
        "cooldown" => "Enfriamiento",
        "rapid_fire" => "Fuego rápido",
        _ => "Detenido",
    }
}

pub fn modifier_name(modifier: &str) -> &'static str {
    match modifier {
        "hidden" => "votos ocultos",
        "inverse" => "gana el menos votado",
        "double" => "doble caos",
        _ => "votación relámpago",
    }
}

pub fn guess_category(id: &str, name: &str) -> String {
    let text = format!("{id} {name}").to_lowercase();
    CATEGORY_RULES.iter().find(|(_, keywords)| keywords.iter().any(|k| text.contains(k))).map_or("Varios", |(category, _)| category).to_string()
}

/// La fuente de GTA SA no entiende UTF-8 (los acentos salen rotos): pasa a ASCII.
/// La ñ se escribe «ni». «~» se saca porque el juego lo lee como código de color.
pub fn game_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' => out.push('a'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' => out.push('i'),
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => out.push('o'),
            'ú' | 'ù' | 'û' | 'ü' => out.push('u'),
            'Á' | 'À' | 'Â' | 'Ä' | 'Ã' => out.push('A'),
            'É' | 'È' | 'Ê' | 'Ë' => out.push('E'),
            'Í' | 'Ì' | 'Î' | 'Ï' => out.push('I'),
            'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' => out.push('O'),
            'Ú' | 'Ù' | 'Û' | 'Ü' => out.push('U'),
            'ñ' => out.push_str("ni"),
            'Ñ' => out.push_str("Ni"),
            'ç' => out.push('c'),
            'Ç' => out.push('C'),
            '·' | '–' | '—' | '~' => out.push('-'),
            '«' | '»' | '“' | '”' => out.push('"'),
            '‘' | '’' => out.push('\''),
            '…' => out.push_str("..."),
            ' '..='}' => out.push(c),
            c if c.is_whitespace() => out.push(' '),
            // ¡, ¿, emojis y otros alfabetos: la fuente no los tiene
            _ => {}
        }
    }
    out
}

fn game_strings(value: &mut Value) {
    match value {
        Value::String(text) => *text = game_text(text),
        Value::Array(list) => list.iter_mut().for_each(game_strings),
        Value::Object(map) => map.values_mut().for_each(game_strings),
        _ => {}
    }
}

/// «1», «#2» u «opción 3» -> índice 0..2.
pub fn parse_vote(message: &str) -> Option<usize> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?i)^\s*(?:#|opci[oó]n\s*)?([123])\s*$").expect("regex de votos"));
    re.captures(message).and_then(|c| c[1].parse::<usize>().ok()).map(|n| n - 1)
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Effect {
    pub id: String,
    pub name: String,
    pub category: String,
    pub enabled: bool,
    severity: Option<String>,
    rarity: Option<String>,
    instant: Option<bool>,
}

impl Effect {
    pub fn is_meta(&self) -> bool {
        self.id.starts_with("meta_")
    }

    fn meta(id: &str, name: &str) -> Self {
        Effect { id: id.to_string(), name: name.to_string(), category: "Meta".to_string(), enabled: true, severity: None, rarity: None, instant: None }
    }
}

/// Anota qué efectos trae la lista del mod y deja apagados los que vienen apagados: todos la primera
/// vez y, después de una actualización, los que se hayan sumado.
fn note_new_effects(cfg: &mut Value, effects: &[Effect]) {
    let ids = |v: &Value| v.as_array().map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>());
    let all: Vec<String> = effects.iter().map(|e| e.id.clone()).collect();
    let mut disabled = ids(&cfg["disabled_effects"]);
    let known = match (&disabled, ids(&cfg["known_effects"])) {
        (None, _) => Vec::new(),
        // Ajustes de antes de guardar esta lista
        (Some(_), None) => all.clone(),
        (Some(_), Some(known)) => known,
    };
    let list = disabled.get_or_insert_default();
    list.extend(effects.iter().filter(|e| !e.enabled && !known.contains(&e.id)).map(|e| e.id.clone()));
    cfg["disabled_effects"] = json!(disabled);
    cfg["known_effects"] = json!(all);
}

/// La lista de efectos de un juego.
pub fn parse_effects(text: &str) -> Vec<Effect> {
    let Ok(Value::Array(raw)) = serde_json::from_str::<Value>(text) else { return Vec::new() };
    raw.iter()
        .filter_map(|item| {
            let id = item["id"].as_str()?.trim();
            if id.is_empty() {
                return None;
            }
            let name = item["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(id).to_string();
            let category = item["category"].as_str().unwrap_or("").trim();
            let category = if category.is_empty() || category == "Otros" { guess_category(id, &name) } else { category.to_string() };
            let severity = item["severity"].as_str().filter(|s| SEVERITIES.iter().any(|(k, _, _)| k == s)).map(str::to_string);
            let rarity = item["rarity"].as_str().filter(|r| RARITIES.iter().any(|(k, _, _)| k == r)).map(str::to_string);
            Some(Effect { id: id.to_string(), name, category, enabled: item["enabled"].as_bool().unwrap_or(true), severity, rarity, instant: item["instant"].as_bool() })
        })
        .collect()
}

/// Lo que dice el `.toml` del mod de GTA SA.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ModConfig {
    pub port: Option<i64>,
    pub chatroom_id: Option<i64>,
    pub drawing: Vec<(String, bool)>,
}

pub fn read_mod_config(text: &str) -> ModConfig {
    let number = |key: &str| crate::words::cached(&format!(r"(?m)^\s*{key}\s*=\s*(\d+)"))?.captures(text)?[1].parse::<i64>().ok();
    let drawing = MOD_DRAWING_KEYS
        .iter()
        .filter_map(|(key, _)| {
            let found = crate::words::cached(&format!(r"(?mi)^\s*{key}\s*=\s*(true|false)"))?.captures(text)?[1].to_lowercase();
            Some((key.to_string(), found == "true"))
        })
        .collect();
    ModConfig { port: number("GUIWebsocketPort"), chatroom_id: number("ChatroomId"), drawing }
}

/// Cambia valores del `.toml` sin tocar el resto (comentarios incluidos).
pub fn replace_mod_values(text: &str, values: &[(&str, String)]) -> Option<String> {
    let mut out = text.to_string();
    for (key, shown) in values {
        let re = Regex::new(&format!(r"(?m)^(\s*{key}\s*=\s*)\S+")).ok()?;
        if !re.is_match(&out) {
            return None;
        }
        out = re.replace_all(&out, |c: &regex::Captures<'_>| format!("{}{shown}", &c[1])).into_owned();
    }
    Some(out)
}

pub fn write_mod_values(path: &Path, values: &[(&str, String)]) -> bool {
    let Ok(text) = std::fs::read_to_string(path) else { return false };
    replace_mod_values(&text, values).is_some_and(|next| std::fs::write(path, next).is_ok())
}

/// Qué hay en la carpeta de Red Dead Redemption 2.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Rdr2Check {
    pub game_found: bool,
    pub scripthook: bool,
    pub asi_loader: bool,
    pub mod_installed: bool,
    pub mod_up_to_date: bool,
    pub config: Value,
}

impl Rdr2Check {
    pub fn problems(&self, app_port: i64) -> Vec<String> {
        if !self.game_found {
            return vec!["en esa carpeta no está RDR2.exe".to_string()];
        }
        let mut found = Vec::new();
        if !self.scripthook || !self.asi_loader {
            found.push("falta Script Hook RDR2 (ScriptHookRDR2.dll y dinput8.dll)".to_string());
        }
        if !self.mod_installed {
            found.push("el mod no está instalado".to_string());
        } else if !self.mod_up_to_date {
            found.push("el mod instalado no es la versión para Streamer Hub o está desactualizado".to_string());
        }
        if self.config.is_object() {
            if self.config["app"] == false {
                found.push("el config.json del mod tiene \"app\": false (no abre la conexión)".to_string());
            }
            let port = self.config["port"].as_i64().unwrap_or(9149);
            if port != app_port {
                found.push(format!("el mod usa el puerto {port} y la app el {app_port}"));
            }
        }
        found
    }
}

const RDR2_ASI: &str = "ChaosMod.asi";

fn rdr2_config(dir: &Path) -> PathBuf {
    dir.join("ChaosMod").join("config.json")
}

pub fn rdr2_bundle(assets: &Path) -> PathBuf {
    assets.join("mods").join("rdr2")
}

pub fn has_rdr2_bundle(assets: &Path) -> bool {
    let bundle = rdr2_bundle(assets);
    bundle.join(RDR2_ASI).is_file() && rdr2_config(&bundle).is_file()
}

/// Si dos archivos tienen lo mismo adentro. La pantalla lo pregunta en cada dibujo: mientras no cambien ni el tamaño
/// ni la fecha de ninguno, vale la respuesta anterior.
fn same_file(a: &Path, b: &Path) -> bool {
    type Stamp = (PathBuf, u64, std::time::SystemTime);
    static LAST: Mutex<Option<([Stamp; 2], bool)>> = Mutex::new(None);
    let stamp = |path: &Path| -> Option<Stamp> {
        let meta = std::fs::metadata(path).ok()?;
        Some((path.to_path_buf(), meta.len(), meta.modified().ok()?))
    };
    let (Some(first), Some(second)) = (stamp(a), stamp(b)) else { return false };
    if first.1 != second.1 {
        return false;
    }
    let key = [first, second];
    if let Some((_, same)) = LAST.locked().as_ref().filter(|(known, _)| *known == key) {
        return *same;
    }
    let same = matches!((std::fs::read(a), std::fs::read(b)), (Ok(x), Ok(y)) if x == y);
    *LAST.locked() = Some((key, same));
    same
}

pub fn check_rdr2(dir: &str, assets: &Path) -> Rdr2Check {
    let dir = Path::new(dir);
    if dir.as_os_str().is_empty() || !dir.is_dir() {
        return Rdr2Check::default();
    }
    let asi = dir.join(RDR2_ASI);
    let bundled = rdr2_bundle(assets).join(RDR2_ASI);
    Rdr2Check {
        game_found: dir.join("RDR2.exe").is_file(),
        scripthook: dir.join("ScriptHookRDR2.dll").is_file(),
        asi_loader: dir.join("dinput8.dll").is_file(),
        mod_installed: asi.is_file(),
        mod_up_to_date: asi.is_file() && has_rdr2_bundle(assets) && same_file(&asi, &bundled),
        config: std::fs::read_to_string(rdr2_config(dir)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null),
    }
}

/// Cambia valores del `config.json` del mod sin tocar el resto.
pub fn write_rdr2_config(dir: &str, values: &[(&str, Value)]) -> bool {
    let path = rdr2_config(Path::new(dir));
    let Some(mut data) = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).filter(Value::is_object) else { return false };
    for (key, value) in values {
        data[*key] = value.clone();
    }
    serde_json::to_string_pretty(&data).is_ok_and(|text| std::fs::write(&path, text + "\n").is_ok())
}

fn backup_once(path: &Path) -> std::io::Result<()> {
    let backup = PathBuf::from(format!("{}.original", path.display()));
    if path.is_file() && !backup.exists() {
        std::fs::copy(path, backup)?;
    }
    Ok(())
}

/// Copia el mod a la carpeta del juego. Lo que había queda guardado con «.original».
pub fn install_rdr2(dir: &str, port: i64, assets: &Path) -> Result<(), String> {
    if !has_rdr2_bundle(assets) {
        return Err("La app no trae el mod compilado (falta assets/mods/rdr2).".to_string());
    }
    let game = Path::new(dir);
    if !game.join("RDR2.exe").is_file() {
        return Err("En esa carpeta no está RDR2.exe.".to_string());
    }
    let bundle = rdr2_bundle(assets);
    let (asi, config) = (game.join(RDR2_ASI), rdr2_config(game));
    let copied = (|| {
        if let Some(parent) = config.parent() {
            std::fs::create_dir_all(parent)?;
        }
        backup_once(&asi)?;
        backup_once(&config)?;
        // Lo que se haya ajustado a mano en el mod no se pierde al actualizarlo
        let bundled = std::fs::read(rdr2_config(&bundle))?;
        if std::fs::read(&config).is_ok_and(|current| current != bundled) {
            std::fs::copy(&config, config.with_extension("json.anterior"))?;
        }
        std::fs::copy(bundle.join(RDR2_ASI), &asi)?;
        std::fs::copy(rdr2_config(&bundle), &config)?;
        Ok::<(), std::io::Error>(())
    })();
    copied.map_err(|e| format!("No se pudo copiar: {e}. Cerrá el juego y probá de nuevo."))?;
    if port != 9149 {
        write_rdr2_config(dir, &[("port", json!(port))]);
    }
    Ok(())
}

/// Qué tiene que hacer la conexión con el juego.
#[derive(Debug, Clone, PartialEq)]
pub enum LinkOrder {
    Start { port: u16, app_connects: bool },
    Stop,
}

struct QueuedEvent {
    action: String,
    subtext: String,
}

pub struct Chaos {
    pub settings: Value,
    assets: PathBuf,
    pub game: String,
    pub effects: Vec<Effect>,
    pub phase: String,
    pub time_left: i64,
    pub phase_total: i64,
    pub options: Vec<Effect>,
    pub votes: [i64; 3],
    pub last_effect: String,
    pub modifiers: BTreeSet<String>,
    pub next_modifiers: BTreeSet<String>,
    pub connected: bool,
    /// Lo que mandó el mod al conectarse: si está prendido (RDR2).
    pub mod_enabled: Option<bool>,
    rng: StdRng,
    voters: HashSet<String>,
    picked: Vec<usize>,
    recent: VecDeque<HashSet<String>>,
    events: VecDeque<QueuedEvent>,
    event_wait: i64,
    ticks: u64,
    votes_dirty: bool,
    chatters: VecDeque<String>,
    changed: bool,
    outgoing: Vec<Value>,
    fired: Vec<Value>,
    logs: Vec<(bool, String)>,
    link: Vec<LinkOrder>,
}

/// Qué efectos no pueden salir en un sorteo.
type Exclude = dyn Fn(&Chaos, &Effect) -> bool;

impl Chaos {
    pub fn new(settings: Value, assets: PathBuf) -> Self {
        let game = settings["game"].as_str().filter(|g| GAMES.iter().any(|(k, _)| k == g)).unwrap_or("sa").to_string();
        let mut engine = Chaos {
            settings,
            assets,
            game,
            effects: Vec::new(),
            phase: "idle".into(),
            time_left: 0,
            phase_total: 0,
            options: Vec::new(),
            votes: [0; 3],
            last_effect: String::new(),
            modifiers: BTreeSet::new(),
            next_modifiers: BTreeSet::new(),
            connected: false,
            mod_enabled: None,
            rng: StdRng::from_os_rng(),
            voters: HashSet::new(),
            picked: Vec::new(),
            recent: VecDeque::new(),
            events: VecDeque::new(),
            event_wait: 0,
            ticks: 0,
            votes_dirty: false,
            chatters: VecDeque::new(),
            changed: true,
            outgoing: Vec::new(),
            fired: Vec::new(),
            logs: Vec::new(),
            link: Vec::new(),
        };
        engine.load_game();
        engine
    }

    pub fn assets(&self) -> &Path {
        &self.assets
    }

    pub fn game_name(&self) -> &'static str {
        GAMES.iter().find(|(k, _)| *k == self.game).map_or("GTA San Andreas", |(_, name)| name)
    }

    fn app_connects(&self) -> bool {
        self.game == "rdr2"
    }

    fn default_port(&self) -> i64 {
        if self.app_connects() { 9149 } else { 42069 }
    }

    /// Los de GTA SA están arriba de todo en los ajustes; los de RDR2, en `rdr2`.
    pub fn game_cfg(&self) -> &Value {
        if self.game == "sa" { &self.settings } else { &self.settings[self.game.as_str()] }
    }

    fn game_cfg_mut(&mut self) -> &mut Value {
        if self.game == "sa" {
            return &mut self.settings;
        }
        let game = self.game.clone();
        if !self.settings[&game].is_object() {
            self.settings[&game] = json!({});
        }
        &mut self.settings[&game]
    }

    pub fn port(&self) -> i64 {
        self.game_cfg()["port"].as_i64().filter(|p| (1025..=65535).contains(p)).unwrap_or(self.default_port())
    }

    fn load_game(&mut self) {
        let file = if self.game == "rdr2" { "chaos_effects_rdr2.json" } else { "chaos_effects.json" };
        self.effects = std::fs::read_to_string(self.assets.join(file)).map(|t| parse_effects(&t)).unwrap_or_default();
        let effects = std::mem::take(&mut self.effects);
        note_new_effects(self.game_cfg_mut(), &effects);
        self.effects = effects;
        self.mod_enabled = None;
    }

    /// Cambia de juego (solo con el Chaos detenido).
    pub fn set_game(&mut self, game: &str) -> bool {
        if !GAMES.iter().any(|(k, _)| *k == game) || self.running() {
            return false;
        }
        if game != self.game {
            self.game = game.to_string();
            self.settings["game"] = json!(game);
            self.recent.clear();
            self.load_game();
            self.changed = true;
        }
        true
    }

    pub fn running(&self) -> bool {
        self.phase != "idle"
    }

    /// «app» o «mod». Solo el mod de GTA SA sabe contar votos de Kick por su cuenta.
    pub fn vote_source(&self) -> &str {
        if self.game == "sa" { self.settings["vote_source"].as_str().unwrap_or("app") } else { "app" }
    }

    pub fn votes_hidden(&self) -> bool {
        self.modifiers.contains("hidden") && self.phase == "voting"
    }

    pub fn pending_events(&self) -> usize {
        self.events.len()
    }

    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Mensajes para mandarle al juego.
    pub fn take_outgoing(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.outgoing)
    }

    /// Los efectos que acaban de salir (para el overlay).
    pub fn take_fired(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.fired)
    }

    pub fn take_logs(&mut self) -> Vec<(bool, String)> {
        std::mem::take(&mut self.logs)
    }

    pub fn take_link(&mut self) -> Vec<LinkOrder> {
        std::mem::take(&mut self.link)
    }

    fn log(&mut self, ok: bool, line: impl Into<String>) {
        self.logs.push((ok, line.into()));
    }

    fn send(&mut self, mut payload: Value) {
        if self.connected {
            if self.game == "sa" {
                game_strings(&mut payload);
            }
            self.outgoing.push(payload);
        }
    }

    fn disabled(&self) -> HashSet<String> {
        self.game_cfg()["disabled_effects"].as_array().map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
    }

    pub fn enabled_effects(&self) -> Vec<Effect> {
        let disabled = self.disabled();
        self.effects.iter().filter(|e| !disabled.contains(&e.id)).cloned().collect()
    }

    pub fn is_enabled(&self, id: &str) -> bool {
        !self.game_cfg()["disabled_effects"].as_array().is_some_and(|list| list.iter().any(|e| e == id))
    }

    pub fn set_effect_enabled(&mut self, id: &str, enabled: bool) {
        let mut disabled: BTreeSet<String> = self.disabled().into_iter().collect();
        if enabled {
            disabled.remove(id);
        } else {
            disabled.insert(id.to_string());
        }
        self.game_cfg_mut()["disabled_effects"] = json!(disabled);
    }

    pub fn level_override(&self, id: &str) -> &Value {
        &self.game_cfg()["effect_overrides"][id]
    }

    pub fn reset_effect_levels(&mut self, id: &str) {
        if let Some(overrides) = self.game_cfg_mut()["effect_overrides"].as_object_mut() {
            overrides.remove(id);
        }
    }

    fn effect(&self, id: &str) -> Option<&Effect> {
        self.effects.iter().find(|e| e.id == id)
    }

    fn base_severity(&self, id: &str) -> String {
        self.effect(id).and_then(|e| e.severity.clone()).unwrap_or_else(|| default_severity(id).to_string())
    }

    fn base_rarity(&self, id: &str) -> String {
        self.effect(id).and_then(|e| e.rarity.clone()).unwrap_or_else(|| default_rarity(id).to_string())
    }

    pub fn is_instant(&self, id: &str) -> bool {
        self.effect(id).and_then(|e| e.instant).unwrap_or_else(|| is_instant_id(id))
    }

    pub fn severity_of(&self, id: &str) -> String {
        self.level_override(id)["severity"].as_str().filter(|s| SEVERITIES.iter().any(|(k, _, _)| k == s)).map_or_else(|| self.base_severity(id), str::to_string)
    }

    pub fn rarity_of(&self, id: &str) -> String {
        self.level_override(id)["rarity"].as_str().filter(|r| RARITIES.iter().any(|(k, _, _)| k == r)).map_or_else(|| self.base_rarity(id), str::to_string)
    }

    /// Cambia gravedad o frecuencia; solo se guarda lo que difiere del valor por defecto.
    pub fn set_effect_level(&mut self, id: &str, severity: Option<&str>, rarity: Option<&str>) {
        let mut entry = self.level_override(id).as_object().cloned().unwrap_or_default();
        if let Some(severity) = severity {
            entry.insert("severity".into(), json!(severity));
            if severity == self.base_severity(id) {
                entry.remove("severity");
            }
        }
        if let Some(rarity) = rarity {
            entry.insert("rarity".into(), json!(rarity));
            if rarity == self.base_rarity(id) {
                entry.remove("rarity");
            }
        }
        let cfg = self.game_cfg_mut();
        if !cfg["effect_overrides"].is_object() {
            cfg["effect_overrides"] = json!({});
        }
        if let Some(overrides) = cfg["effect_overrides"].as_object_mut() {
            if entry.is_empty() {
                overrides.remove(id);
            } else {
                overrides.insert(id.to_string(), Value::Object(entry));
            }
        }
    }

    pub fn severity_seconds(&self, severity: &str) -> i64 {
        let default = SEVERITIES.iter().find(|(k, _, _)| *k == severity).map_or(30, |(_, _, s)| *s);
        self.settings["severity_seconds"][severity].as_i64().filter(|s| *s > 0).unwrap_or(default)
    }

    fn duration_ms(&self, effect: &Effect) -> i64 {
        self.severity_seconds(&self.severity_of(&effect.id)) * 1000
    }

    /// Sorteo pesado por frecuencia, sin repetir. Con `fresh`, evita lo que salió hace poco.
    fn pick(&mut self, count: usize, exclude: Option<&Exclude>, fresh: bool) -> Vec<Effect> {
        let mut pool = self.enabled_effects();
        if let Some(exclude) = exclude {
            pool.retain(|e| !exclude(self, e));
        }
        if fresh && !self.recent.is_empty() {
            let unseen: Vec<Effect> = pool.iter().filter(|e| !self.recent.iter().any(|ids| ids.contains(&e.id))).cloned().collect();
            if unseen.len() >= count {
                pool = unseen;
            }
        }
        let mut picked = Vec::new();
        while !pool.is_empty() && picked.len() < count {
            let weights: Vec<u32> = pool.iter().map(|e| rarity_weight(&self.rarity_of(&e.id))).collect();
            let mut ticket = self.rng.random_range(0..weights.iter().sum::<u32>());
            let index = weights
                .iter()
                .position(|w| {
                    if ticket < *w {
                        return true;
                    }
                    ticket -= w;
                    false
                })
                .unwrap_or(0);
            picked.push(pool.remove(index));
        }
        picked
    }

    fn remember(&mut self, ids: HashSet<String>) {
        let keep = self.settings["no_repeat_rounds"].as_u64().unwrap_or(4) as usize;
        self.recent.push_back(ids);
        while self.recent.len() > keep {
            self.recent.pop_front();
        }
    }

    fn enabled_meta(&self) -> Vec<Effect> {
        let disabled: Vec<&str> = self.settings["meta_disabled"].as_array().map(|l| l.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        META_EFFECTS.iter().filter(|(id, _, _)| !disabled.contains(id)).map(|(id, name, _)| Effect::meta(id, name)).collect()
    }

    pub fn start(&mut self) -> bool {
        if self.running() {
            return true;
        }
        if self.enabled_effects().len() < 3 {
            self.log(false, "Hacen falta al menos 3 efectos habilitados.");
            return false;
        }
        let port = self.port();
        self.link.push(LinkOrder::Start { port: port as u16, app_connects: self.app_connects() });
        self.log(true, format!("Chaos de {} iniciado. Esperando al juego en el puerto {port}…", self.game_name()));
        self.start_round();
        true
    }

    pub fn stop(&mut self) {
        if self.app_connects() {
            // Que el mod deje de dibujar la barra y la votación
            self.send(json!({ "type": "idle" }));
        } else {
            // El mod de SA deja dibujada la última votación: se borra mandándola vacía
            let empty = ["", "", ""];
            self.send(json!({ "type": "votes", "data": { "effects": empty, "effectIDs": empty, "votes": [0, 0, 0], "pickedChoice": -1, "countKick": false } }));
            self.send(json!({ "type": "time", "data": { "remaining": 0, "cooldown": 1, "mode": "", "rapidFire": false } }));
        }
        self.link.push(LinkOrder::Stop);
        self.connected = false;
        self.mod_enabled = None;
        self.phase = "idle".into();
        self.time_left = 0;
        self.options.clear();
        self.votes = [0; 3];
        self.modifiers.clear();
        self.next_modifiers.clear();
        self.events.clear();
        self.event_wait = 0;
        self.changed = true;
        self.log(true, "Chaos detenido.");
    }

    /// No se pudo abrir la conexión con el juego.
    pub fn link_failed(&mut self, error: String) {
        self.log(false, error);
        if self.running() {
            self.stop();
        }
    }

    fn set_phase(&mut self, phase: &str, seconds: i64) {
        self.phase = phase.to_string();
        self.time_left = seconds;
        self.phase_total = seconds;
        self.ticks = 0;
        self.changed = true;
    }

    fn start_round(&mut self) {
        self.modifiers = std::mem::take(&mut self.next_modifiers);
        let metas = if self.vote_source() == "app" && self.modifiers.is_empty() { self.enabled_meta() } else { Vec::new() };
        let chance = self.settings["meta_chance"].as_f64().unwrap_or(15.0);
        if !metas.is_empty() && self.rng.random::<f64>() * 100.0 < chance {
            let mut options = self.pick(2, None, true);
            if let Some(meta) = metas.choose(&mut self.rng) {
                options.push(meta.clone());
            }
            options.shuffle(&mut self.rng);
            self.options = options;
        } else {
            self.options = self.pick(3, None, true);
        }
        self.remember(self.options.iter().filter(|e| !e.is_meta()).map(|e| e.id.clone()).collect());
        self.votes = [0; 3];
        self.voters.clear();
        self.picked.clear();
        let two_phase = self.settings["two_phase"].as_bool().unwrap_or(false);
        let mut seconds = self.settings[if two_phase { "vote_window" } else { "interval" }].as_i64().unwrap_or(30);
        if self.modifiers.contains("lightning") {
            seconds = LIGHTNING_SECONDS;
        }
        self.set_phase("voting", seconds.max(5));
        self.send_votes(VOTE_UNDETERMINED);
        self.send_time();
        let rules = if self.modifiers.is_empty() { String::new() } else { format!(" [{}]", self.modifiers.iter().map(|m| modifier_name(m)).collect::<Vec<_>>().join(", ")) };
        let names: Vec<String> = self.options.iter().enumerate().map(|(i, e)| format!("{}) {}", i + 1, e.name)).collect();
        self.log(true, format!("Nueva votación{rules}: {}", names.join(" · ")));
    }

    fn mode_label(&self) -> &'static str {
        match self.phase.as_str() {
            "voting" => "Votación",
            "cooldown" => "Próxima votación",
            "rapid_fire" => "Fuego rápido",
            _ => "",
        }
    }

    fn send_time(&mut self) {
        // El mod de GTA SA lee milisegundos; el de RDR2, segundos
        let unit = if self.game == "sa" { 1000 } else { 1 };
        let data = json!({ "remaining": self.time_left.max(0) * unit, "cooldown": self.phase_total.max(1) * unit, "mode": self.mode_label(), "rapidFire": self.phase == "rapid_fire" });
        self.send(json!({ "type": "time", "data": data }));
    }

    /// Muestra u oculta la votación dibujada en el juego.
    pub fn refresh_game_voting(&mut self) {
        if self.phase == "voting" {
            self.send_votes(VOTE_UNDETERMINED);
        } else if self.phase == "cooldown" && self.vote_source() == "app" && !self.picked.is_empty() {
            self.send_votes(self.picked.iter().map(|i| 1i64 << i).sum());
        }
    }

    fn send_votes(&mut self, picked: i64) {
        let votes = if self.vote_source() != "app" {
            [0; 3]
        } else if picked == VOTE_UNDETERMINED && self.modifiers.contains("hidden") {
            // El mod dibuja «?%»
            [-1; 3]
        } else {
            self.votes
        };
        let show = self.settings["game_voting"].as_bool().unwrap_or(true);
        // Sin descripción el mod no dibuja la opción: así se apaga la votación en el juego
        let mut names: Vec<String> = self.options.iter().enumerate().map(|(i, e)| if show { format!("{}. {}", i + 1, e.name) } else { String::new() }).collect();
        let mut ids: Vec<&str> = self.options.iter().map(|e| e.id.as_str()).collect();
        if self.game == "sa" {
            // El mod de SA lee siempre tres opciones; con menos efectos habilitados van vacías
            names.resize(3, String::new());
            ids.resize(3, "");
        }
        let mut data = json!({ "effects": names, "effectIDs": ids, "votes": votes, "pickedChoice": picked });
        if self.game == "sa" {
            // Sin esto el mod suma los votos de Kick que cuenta él a los de la app
            data["countKick"] = json!(self.vote_source() == "mod");
        }
        self.send(json!({ "type": "votes", "data": data }));
    }

    pub fn fire_effect(&mut self, effect: &Effect, subtext: &str, duration_ms: Option<i64>) {
        let severity = self.severity_of(&effect.id);
        let duration = duration_ms.unwrap_or_else(|| self.duration_ms(effect));
        let instant = self.is_instant(&effect.id);
        let shown = if duration_ms.is_none() && !instant { format!("{} · {subtext}", severity_name(&severity)) } else { subtext.to_string() };
        self.send(json!({ "type": "effect", "data": { "effectID": effect.id, "displayName": effect.name, "duration": duration, "subtext": shown } }));
        self.last_effect = effect.name.clone();
        self.fired.push(json!({ "name": effect.name, "subtext": subtext, "severity": severity, "seconds": if instant { 0 } else { duration / 1000 }, "meta": false }));
        self.changed = true;
    }

    /// Lanza a mano un efecto de la lista.
    pub fn fire_by_id(&mut self, id: &str) -> bool {
        let Some(effect) = self.effect(id).cloned() else { return false };
        self.fire_effect(&effect, "Elegido por el streamer", None);
        self.log(true, format!("{} (lanzado a mano)", effect.name));
        true
    }

    fn show_meta(&mut self, meta: &Effect, subtext: &str) {
        self.send(json!({ "type": "effect", "data": { "effectID": EMPTY_EFFECT_ID, "displayName": meta.name, "duration": 10000, "subtext": subtext } }));
        self.last_effect = meta.name.clone();
        self.fired.push(json!({ "name": meta.name, "subtext": subtext, "severity": "", "seconds": 0, "meta": true }));
        self.changed = true;
    }

    fn apply_meta(&mut self, meta: &Effect, subtext: &str) {
        if meta.id == "meta_triple" {
            self.show_meta(meta, subtext);
            for effect in self.pick(3, None, true) {
                self.fire_effect(&effect, "Triple caos", None);
                self.log(true, format!("{} (triple caos)", effect.name));
            }
            return;
        }
        let modifier = meta.id.trim_start_matches("meta_").to_string();
        self.show_meta(meta, "Próxima votación");
        self.log(true, format!("Próxima votación: {}", modifier_name(&modifier)));
        self.next_modifiers.insert(modifier);
    }

    pub fn overlay_state(&self) -> Value {
        let hidden = self.votes_hidden();
        let options: Vec<Value> = if matches!(self.phase.as_str(), "voting" | "cooldown") {
            self.options
                .iter()
                .enumerate()
                .map(|(i, e)| json!({ "name": e.name, "severity": if e.is_meta() { String::new() } else { self.severity_of(&e.id) }, "meta": e.is_meta(), "votes": if hidden { Value::Null } else { json!(self.votes[i]) } }))
                .collect()
        } else {
            Vec::new()
        };
        let overlay = &self.settings["overlay"];
        let names = |set: &BTreeSet<String>| set.iter().map(|m| modifier_name(m)).collect::<Vec<_>>();
        json!({
            "running": self.running(), "phase": self.phase, "mode": self.mode_label(), "timeLeft": self.time_left.max(0),
            "total": self.phase_total.max(1), "options": options, "hidden": hidden,
            "totalVotes": if hidden { Value::Null } else { json!(self.votes.iter().sum::<i64>()) },
            "picked": self.picked, "rules": names(&self.modifiers), "next": names(&self.next_modifiers),
            "pending": self.events.len(), "appVotes": self.vote_source() == "app", "game": self.game,
            "style": overlay["style"].as_str().unwrap_or("lacquer"),
            "position": if overlay["position"].as_str().unwrap_or("bottom").starts_with("top") { "top" } else { "bottom" },
            "showEffects": overlay["show_effects"].as_bool().unwrap_or(true),
        })
    }

    /// Ronda de mentira para ver el overlay sin el juego. No toca el estado del Chaos.
    pub fn demo_overlay(&mut self) -> Option<(Value, Value)> {
        if self.running() {
            self.log(false, "El Chaos está andando: el overlay ya muestra la ronda real.");
            return None;
        }
        let picks = self.pick(2, None, false);
        let (first, second) = (picks.first()?, picks.get(1)?);
        let option = |e: &Effect, votes: i64| json!({ "name": e.name, "severity": self.severity_of(&e.id), "meta": false, "votes": votes });
        let mut state = self.overlay_state();
        state["running"] = json!(true);
        state["phase"] = json!("voting");
        state["mode"] = json!("Votación");
        state["timeLeft"] = json!(18);
        state["total"] = json!(30);
        state["options"] = json!([option(first, 7), { "name": "Doble caos", "severity": "", "meta": true, "votes": 5 }, option(second, 3)]);
        state["totalVotes"] = json!(15);
        state["rules"] = json!(["votación relámpago"]);
        state["pending"] = json!(1);
        let effect = json!({ "name": first.name, "subtext": "Sub de @uplifto", "severity": self.severity_of(&first.id), "seconds": self.duration_ms(first) / 1000, "meta": false });
        Some((state, effect))
    }

    /// Cuatro veces por segundo.
    pub fn tick(&mut self) {
        if !self.running() {
            return;
        }
        self.ticks += 1;
        let second = self.ticks.is_multiple_of(4);
        if second {
            let before = self.phase == "rapid_fire";
            self.run_events();
            if !before && self.phase == "rapid_fire" {
                return; // recién arranca: el primer segundo se descuenta en el próximo
            }
        }
        if self.phase == "rapid_fire" {
            if self.ticks.is_multiple_of(2) {
                let excluded: Vec<&str> = if self.game == "rdr2" { RDR2_RAPID_EXCLUDED.iter().chain(&RDR2_RAPID_EXCLUDED_MORE).copied().collect() } else { SA_RAPID_EXCLUDED.to_vec() };
                let exclude = move |_: &Self, e: &Effect| excluded.iter().any(|k| e.id.contains(k));
                for effect in self.pick(1, Some(&exclude), false) {
                    self.fire_effect(&effect, "Fuego rápido", Some(5000));
                    self.log(true, format!("{} (fuego rápido)", effect.name));
                }
            }
            if second {
                self.time_left -= 1;
                self.send_time();
                if self.time_left <= 0 {
                    self.set_phase("cooldown", RAPID_FIRE_COOLDOWN);
                    self.send_time();
                }
                self.changed = true;
            }
            return;
        }
        if self.votes_dirty && self.phase == "voting" {
            self.votes_dirty = false;
            if !self.votes_hidden() {
                self.send_votes(VOTE_UNDETERMINED);
            }
        }
        if !second {
            return;
        }
        self.time_left -= 1;
        self.send_time();
        self.changed = true;
        if self.time_left > 0 {
            return;
        }
        if self.phase == "voting" {
            self.finish_vote();
            let two_phase = self.settings["two_phase"].as_bool().unwrap_or(false);
            let wait = if two_phase { self.settings["interval"].as_i64().unwrap_or(30).max(5) } else { RESULT_SECONDS };
            self.set_phase("cooldown", wait);
            self.send_time();
        } else if self.phase == "cooldown" {
            self.start_round();
        }
    }

    /// Índices ganadores según el modo de votación y las reglas de la ronda.
    fn winners(&mut self) -> Vec<usize> {
        let count = if self.modifiers.contains("double") { 2 } else { 1 };
        let mut indexes: Vec<usize> = (0..self.options.len()).collect();
        // Desempate al azar
        indexes.shuffle(&mut self.rng);
        if self.votes.iter().sum::<i64>() == 0 {
            indexes.truncate(count);
            return indexes;
        }
        if self.modifiers.contains("inverse") {
            indexes.sort_by_key(|i| self.votes[*i]);
        } else if self.settings["vote_mode"] == "proportional" {
            let mut picked = Vec::new();
            while picked.len() < count.min(indexes.len()) {
                let left: Vec<usize> = indexes.iter().copied().filter(|i| !picked.contains(i)).collect();
                let total: i64 = left.iter().map(|i| self.votes[*i]).sum();
                if total <= 0 {
                    picked.push(left[0]);
                    continue;
                }
                let mut ticket = self.rng.random_range(0..total);
                let chosen = left
                    .iter()
                    .copied()
                    .find(|i| {
                        if ticket < self.votes[*i] {
                            return true;
                        }
                        ticket -= self.votes[*i];
                        false
                    })
                    .unwrap_or(left[0]);
                picked.push(chosen);
            }
            return picked;
        } else {
            indexes.sort_by_key(|i| -self.votes[*i]);
        }
        indexes.truncate(count);
        indexes
    }

    fn finish_vote(&mut self) {
        if self.options.is_empty() {
            return;
        }
        if self.vote_source() == "mod" {
            let durations: Vec<i64> = self.options.iter().map(|e| self.duration_ms(e)).collect();
            let duration = self.severity_seconds("normal") * 1000;
            self.send(json!({ "type": "pick_winner", "data": { "duration": duration, "durations": durations } }));
            self.log(true, "Votación cerrada: el mod elige el ganador con los votos de Kick.");
            return;
        }
        let winners = self.winners();
        self.picked = winners.clone();
        self.send_votes(winners.iter().map(|i| 1i64 << i).sum());
        let total: i64 = self.votes.iter().sum();
        for index in winners {
            let effect = self.options[index].clone();
            let votes = self.votes[index];
            let subtext = if total > 0 { format!("Chat · {votes} de {total} votos") } else { "Elegido al azar".to_string() };
            if effect.is_meta() {
                self.apply_meta(&effect, &subtext);
            } else {
                self.fire_effect(&effect, &subtext, None);
            }
            self.log(true, format!("Ganó {} ({votes} de {total} votos)", effect.name));
        }
    }

    /// Votos 1, 2 o 3 desde el chat unificado.
    pub fn handle_chat(&mut self, message: &ChatMessage) {
        let user = message.username.trim();
        if !user.is_empty() && self.running() {
            self.chatters.retain(|c| c != user);
            self.chatters.push_back(user.to_string());
            if self.chatters.len() > MAX_CHATTERS {
                self.chatters.pop_front();
            }
        }
        if !self.running() || self.vote_source() != "app" {
            return;
        }
        let platform = message.platform.key();
        if !self.settings["platforms"][platform].as_bool().unwrap_or(true) {
            return;
        }
        if message.kind.as_deref() == Some("reward") {
            if let Some(title) = message.reward_title.as_deref().filter(|t| !t.is_empty()) {
                self.handle_reward(title, user);
                return;
            }
        }
        if self.phase != "voting" {
            return;
        }
        let Some(index) = parse_vote(&message.message).filter(|i| *i < self.options.len()) else { return };
        if self.voters.insert(format!("{platform}:{}", message.username.to_lowercase())) {
            self.votes[index] += 1;
            self.votes_dirty = true;
            self.changed = true;
        }
    }

    /// Subs, donaciones, raids...: según la configuración, encolan un efecto o el fuego rápido.
    pub fn handle_alert(&mut self, alert: &Alert) {
        let cfg = &self.settings["events"];
        if !self.running() || !cfg["enabled"].as_bool().unwrap_or(true) {
            return;
        }
        // Un regalo de TikTok no es una sub regalada: tiene su propia regla y su mínimo
        let kind = if alert.kind == "gift" && alert.platform == "tiktok" { "tiktok_gift" } else { alert.kind.as_str() };
        let rule = &cfg["types"][kind];
        let action = rule["action"].as_str().unwrap_or("none").to_string();
        if action == "none" || (!alert.platform.is_empty() && !self.settings["platforms"][alert.platform.as_str()].as_bool().unwrap_or(true)) {
            return;
        }
        let amount = if alert.amount == 0.0 { 1.0 } else { alert.amount };
        if amount < rule["min"].as_f64().unwrap_or(0.0) {
            return;
        }
        let name = EVENT_TYPES.iter().find(|(k, _)| *k == kind).map_or(kind, |(_, n)| n).to_string();
        if self.events.len() >= EVENT_QUEUE_MAX {
            self.log(false, format!("Cola de eventos llena: se descartó el {name}."));
            return;
        }
        let user = if alert.username.is_empty() { "alguien" } else { &alert.username };
        self.events.push_back(QueuedEvent { action, subtext: format!("{name} de @{user}") });
        self.changed = true;
    }

    /// Lanza los efectos de eventos de a uno, separados por `events.gap` segundos.
    /// Lo que se manda con el juego cerrado o el mod apagado se pierde.
    fn game_ready(&self) -> bool {
        self.connected && self.mod_enabled != Some(false)
    }

    /// Los eventos esperan en la cola hasta que el juego los pueda recibir.
    fn run_events(&mut self) {
        if !self.game_ready() {
            return;
        }
        if self.event_wait > 0 {
            self.event_wait -= 1;
            return;
        }
        if self.phase == "rapid_fire" {
            return;
        }
        // El fuego rápido espera a la próxima votación, sin frenar a los que vienen detrás
        let voting = self.phase == "voting";
        let next = self.events.iter().position(|e| voting || e.action != "rapid_fire");
        let Some(event) = next.and_then(|i| self.events.remove(i)) else { return };
        if event.action == "rapid_fire" {
            self.trigger_rapid_fire();
        } else {
            let levels: Option<&[&str]> = match event.action.as_str() {
                "suave" => Some(&["suave"]),
                "heavy" => Some(&["fuerte", "extremo"]),
                _ => None,
            };
            let filter = levels.map(|levels| move |engine: &Self, e: &Effect| !levels.contains(&engine.severity_of(&e.id).as_str()));
            let mut picked = match &filter {
                Some(filter) => self.pick(1, Some(filter), false),
                None => Vec::new(),
            };
            if picked.is_empty() {
                picked = self.pick(1, None, false);
            }
            for effect in picked {
                self.fire_effect(&effect, &event.subtext, None);
                self.log(true, format!("{} ({})", effect.name, event.subtext));
            }
        }
        self.event_wait = self.settings["events"]["gap"].as_i64().unwrap_or(8).max(0);
        self.changed = true;
    }

    /// El canje ya gastó los puntos: si no se puede lanzar en el momento, espera en la cola.
    fn handle_reward(&mut self, title: &str, user: &str) {
        let wanted = self.settings["rapid_fire_reward"].as_str().unwrap_or("").trim().to_lowercase();
        if wanted.is_empty() || title.trim().to_lowercase() != wanted || (self.game_ready() && self.trigger_rapid_fire()) {
            return;
        }
        self.queue_reward(&format!("@{user}"));
    }

    fn queue_reward(&mut self, who: &str) {
        if self.events.len() >= EVENT_QUEUE_MAX {
            self.log(false, format!("Cola de eventos llena: se descartó el canje de {who}."));
            return;
        }
        self.events.push_back(QueuedEvent { action: "rapid_fire".into(), subtext: format!("Canje de {who}") });
        self.log(true, format!("Canje de {who}: el fuego rápido sale en la próxima votación."));
        self.changed = true;
    }

    pub fn trigger_rapid_fire(&mut self) -> bool {
        if matches!(self.phase.as_str(), "idle" | "rapid_fire" | "cooldown") {
            return false;
        }
        self.set_phase("rapid_fire", self.settings["rapid_fire_seconds"].as_i64().unwrap_or(15).max(5));
        self.send_time();
        self.log(true, "¡Fuego rápido!");
        true
    }

    /// Llegó un mensaje del juego.
    pub fn on_game_message(&mut self, data: &Value) {
        let payload = &data["data"];
        match data["type"].as_str() {
            Some("rapid_fire") => {
                if !(self.game_ready() && self.trigger_rapid_fire()) && self.running() {
                    self.queue_reward("Kick");
                }
            }
            Some("hello") => self.on_hello(payload),
            Some("status") => {
                let on = payload["enabled"].as_bool().unwrap_or(false);
                self.mod_enabled = Some(on);
                self.log(on, if on { "El mod se prendió en el juego." } else { "El mod se apagó en el juego (F7): los efectos no van a salir hasta prenderlo." });
                self.changed = true;
            }
            Some("request_viewer_name") => {
                let chatters: Vec<String> = self.chatters.iter().cloned().collect();
                let name = chatters.choose(&mut self.rng).cloned().unwrap_or_else(|| "Alguien del chat".to_string());
                self.send(json!({ "type": "viewer_name", "data": { "name": name } }));
                self.log(true, format!("Aparece @{name} en el juego"));
            }
            _ => {}
        }
    }

    /// El mod de RDR2 se presenta: versión, si está prendido y sus efectos.
    fn on_hello(&mut self, payload: &Value) {
        let ids: HashSet<&str> = payload["effects"].as_array().into_iter().flatten().filter_map(|e| e["id"].as_str()).collect();
        self.mod_enabled = Some(payload["enabled"].as_bool().unwrap_or(false));
        self.log(true, format!("Mod {} conectado: {} efectos.", payload["version"].as_str().unwrap_or("?"), ids.len()));
        if payload["protocol"].as_i64() != Some(MOD_PROTOCOL) {
            self.log(false, "El mod del juego usa otra versión del protocolo y puede no andar bien: instalá el que viene con esta app.");
        }
        let missing: Vec<String> = self.effects.iter().filter(|e| !ids.is_empty() && !ids.contains(e.id.as_str())).map(|e| e.name.clone()).collect();
        if !missing.is_empty() {
            let more = if missing.len() > 5 { "…" } else { "" };
            self.log(false, format!("El mod no tiene {} efecto(s) de la lista y no van a hacer nada: {}{more}", missing.len(), missing[..missing.len().min(5)].join(", ")));
        }
        self.changed = true;
    }

    /// Alguien intentó conectarse al puerto y no se lo dejó.
    pub fn link_rejected(&mut self, reason: String) {
        self.log(false, reason);
    }

    /// Se conectó o se desconectó el juego.
    pub fn on_connection(&mut self, connected: bool) {
        self.connected = connected;
        if !connected {
            self.mod_enabled = None;
        }
        self.log(connected, if connected { "Juego conectado." } else { "El juego se desconectó." });
        self.changed = true;
        if connected && self.phase == "voting" {
            self.send_votes(VOTE_UNDETERMINED);
            self.send_time();
        }
    }
}

#[cfg(test)]
mod reglas;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::{format as alert, AlertInput};
    use crate::events::Platform;

    const LIST: &str = r#"[
        {"id":"effect_one_hit_ko","name":"Un golpe"},{"id":"effect_big_heads","name":"Cabezones"},
        {"id":"effect_get_wasted","name":"Morir"},{"id":"effect_mate","name":"Mate"},
        {"id":"effect_blind","name":"Ciego","enabled":false},{"id":"","name":"Sin id"}
    ]"#;

    fn engine() -> Chaos {
        let mut e = Chaos::new(default_settings(), PathBuf::new());
        e.effects = parse_effects(LIST);
        e.settings["disabled_effects"] = json!(["effect_blind"]);
        e.settings["meta_chance"] = json!(0);
        e.connected = true;
        e
    }

    fn chat(user: &str, text: &str) -> ChatMessage {
        ChatMessage::plain(Platform::Kick, user.into(), "#fff".into(), text.into(), vec![])
    }

    /// Avanza `seconds` segundos de juego.
    fn run(e: &mut Chaos, seconds: u32) {
        (0..seconds * 4).for_each(|_| e.tick());
    }

    #[test]
    fn entiende_los_votos() {
        assert_eq!(parse_vote("1"), Some(0));
        assert_eq!(parse_vote(" #2 "), Some(1));
        assert_eq!(parse_vote("Opción 3"), Some(2));
        assert_eq!(parse_vote("4"), None);
        assert_eq!(parse_vote("voto 1"), None);
    }

    #[test]
    fn clasifica_los_efectos() {
        assert_eq!(default_severity("effect_one_hit_ko"), "extremo");
        assert_eq!(default_severity("effect_blind"), "fuerte");
        assert_eq!(default_severity("effect_ped_size_new"), "suave");
        assert_eq!(default_severity("effect_algo_nuevo"), "normal");
        assert_eq!(default_rarity("effect_get_wasted"), "muy_raro");
        assert!(is_instant_id("effect_get_wasted"));
        assert_eq!(guess_category("effect_x", "Armadura de oro"), "Salud y estadísticas");
        assert_eq!(parse_effects(LIST).len(), 5);
    }

    #[test]
    fn una_ronda_cuenta_votos_y_lanza_al_ganador() {
        let mut e = engine();
        assert!(e.start());
        assert_eq!((e.phase.as_str(), e.options.len()), ("voting", 3));
        e.handle_chat(&chat("ana", "2"));
        e.handle_chat(&chat("ana", "1"));
        e.handle_chat(&chat("beto", "2"));
        assert_eq!(e.votes, [0, 2, 0]);
        let winner = e.options[1].name.clone();
        e.take_fired();
        run(&mut e, 30);
        assert_eq!(e.last_effect, winner);
        assert_eq!(e.take_fired()[0]["name"], winner.as_str());
        // El ganador queda marcado unos segundos antes de la votación siguiente
        assert_eq!((e.phase.as_str(), e.votes), ("cooldown", [0, 2, 0]));
        run(&mut e, RESULT_SECONDS as u32);
        assert_eq!((e.phase.as_str(), e.votes), ("voting", [0, 0, 0]));
    }

    #[test]
    fn hacen_falta_tres_efectos() {
        let mut e = engine();
        e.effects.truncate(2);
        assert!(!e.start());
        assert_eq!(e.phase, "idle");
    }

    #[test]
    fn los_votos_ocultos_no_se_muestran() {
        let mut e = engine();
        e.next_modifiers.insert("hidden".to_string());
        e.start();
        e.handle_chat(&chat("ana", "1"));
        let state = e.overlay_state();
        assert_eq!((state["hidden"].as_bool(), state["totalVotes"].is_null()), (Some(true), true));
        assert!(state["options"][0]["votes"].is_null());
    }

    #[test]
    fn gana_el_menos_votado_con_esa_regla() {
        let mut e = engine();
        e.start();
        e.modifiers.insert("inverse".to_string());
        e.votes = [5, 1, 3];
        assert_eq!(e.winners(), vec![1]);
        e.modifiers.clear();
        e.modifiers.insert("double".to_string());
        let mut two = e.winners();
        two.sort_unstable();
        assert_eq!(two, vec![0, 2]);
    }

    #[test]
    fn los_niveles_guardan_solo_lo_distinto() {
        let mut e = engine();
        e.set_effect_level("effect_mate", Some("extremo"), None);
        assert_eq!(e.severity_of("effect_mate"), "extremo");
        e.set_effect_level("effect_mate", Some("suave"), None);
        assert!(e.level_override("effect_mate").is_null());
    }

    #[test]
    fn los_eventos_salen_separados_y_con_tope() {
        let mut e = engine();
        e.start();
        let sub = || alert(AlertInput { kind: "sub", platform: "kick", username: "ana".into(), ..Default::default() });
        for _ in 0..EVENT_QUEUE_MAX + 3 {
            e.handle_alert(&sub());
        }
        assert_eq!(e.pending_events(), EVENT_QUEUE_MAX);
        let gap = e.settings["events"]["gap"].as_i64().unwrap() as u32;
        run(&mut e, 1);
        assert_eq!(e.pending_events(), EVENT_QUEUE_MAX - 1);
        run(&mut e, gap);
        assert_eq!(e.pending_events(), EVENT_QUEUE_MAX - 1, "todavía no pasó la separación");
        run(&mut e, 1);
        assert_eq!(e.pending_events(), EVENT_QUEUE_MAX - 2);
    }

    #[test]
    fn un_canje_en_espera_no_frena_a_los_eventos() {
        let mut e = engine();
        e.start();
        e.on_connection(true);
        e.set_phase("cooldown", 30);
        e.queue_reward("@ana");
        e.events.push_back(QueuedEvent { action: "random".into(), subtext: "Sub de @beto".into() });
        e.run_events();
        assert_eq!(e.events.iter().map(|e| e.action.as_str()).collect::<Vec<_>>(), ["rapid_fire"]);
    }

    #[test]
    fn detener_no_arrastra_el_estado_del_juego() {
        let mut e = engine();
        e.start();
        e.on_connection(true);
        e.on_game_message(&json!({ "type": "status", "data": { "enabled": false } }));
        e.on_game_message(&json!({ "type": "rapid_fire" }));
        assert_eq!((e.phase.as_str(), e.pending_events()), ("voting", 1), "con el mod apagado espera");
        e.stop();
        e.start();
        e.on_connection(true);
        assert!(e.game_ready());
    }

    #[test]
    fn el_canje_que_cuenta_el_mod_tambien_espera() {
        let mut e = engine();
        let rapid = json!({ "type": "rapid_fire" });
        e.on_game_message(&rapid);
        assert_eq!(e.pending_events(), 0, "sin empezar no se guarda");
        e.start();
        e.set_phase("cooldown", 5);
        e.on_game_message(&rapid);
        assert_eq!((e.phase.as_str(), e.pending_events()), ("cooldown", 1));
        for _ in 0..60 {
            e.tick();
            if e.phase == "rapid_fire" {
                break;
            }
        }
        assert_eq!(e.phase, "rapid_fire");
        assert_eq!(e.time_left, e.settings["rapid_fire_seconds"].as_i64().unwrap(), "arranca con el tiempo completo");
    }

    #[test]
    fn un_efecto_nuevo_que_viene_apagado_no_se_prende_solo() {
        let effect = |id: &str, enabled: bool| Effect { id: id.into(), name: id.into(), enabled, ..Default::default() };
        let mut cfg = json!({ "disabled_effects": null, "known_effects": null });
        let old = vec![effect("a", true), effect("b", false)];
        note_new_effects(&mut cfg, &old);
        assert_eq!(cfg["disabled_effects"], json!(["b"]));
        // El usuario prende «b» y actualiza a una versión con dos más
        cfg["disabled_effects"] = json!([]);
        let new = [old, vec![effect("c", false), effect("d", true)]].concat();
        note_new_effects(&mut cfg, &new);
        assert_eq!(cfg["disabled_effects"], json!(["c"]));
        note_new_effects(&mut cfg, &new);
        assert_eq!(cfg["disabled_effects"], json!(["c"]));
    }

    #[test]
    fn un_evento_lanza_un_efecto_separado() {
        let mut e = engine();
        e.start();
        e.handle_alert(&alert(AlertInput { kind: "sub", platform: "kick", username: "ana".into(), ..Default::default() }));
        assert_eq!(e.pending_events(), 1);
        run(&mut e, 1);
        assert_eq!(e.pending_events(), 0);
        assert!(e.take_fired()[0]["subtext"].as_str().unwrap().contains("@ana"));
        e.handle_alert(&alert(AlertInput { kind: "gift", platform: "kick", username: "ana".into(), amount: Some(1.0), ..Default::default() }));
        assert_eq!(e.pending_events(), 0);
    }

    #[test]
    fn con_el_juego_cerrado_nada_se_gasta() {
        let mut e = engine();
        e.start();
        let sub = alert(AlertInput { kind: "sub", platform: "kick", username: "ana".into(), ..Default::default() });
        let mut reward = chat("ana", "");
        reward.kind = Some("reward".into());
        reward.reward_title = Some("rapid fire".into());
        for (connected, enabled) in [(false, None), (true, Some(false))] {
            (e.connected, e.mod_enabled) = (connected, enabled);
            e.events.clear();
            e.handle_alert(&sub);
            e.handle_chat(&reward);
            run(&mut e, 3);
            assert_eq!((e.phase.as_str(), e.pending_events()), ("voting", 2), "conectado: {connected}");
        }
        e.mod_enabled = Some(true);
        run(&mut e, 1);
        assert_eq!(e.pending_events(), 1);
    }

    #[test]
    fn ocultar_la_votacion_vale_tambien_en_la_espera() {
        let mut e = engine();
        e.start();
        e.finish_vote();
        e.set_phase("cooldown", 20);
        e.take_outgoing();
        e.settings["game_voting"] = json!(false);
        e.refresh_game_voting();
        let sent = e.take_outgoing();
        assert!(sent[0]["data"]["effects"].as_array().unwrap().iter().all(|name| name == ""));
        assert!(sent[0]["data"]["pickedChoice"].as_i64().unwrap() > 0, "sigue marcando al ganador");
    }

    #[test]
    fn un_canje_entre_votaciones_espera_a_la_proxima() {
        let mut e = engine();
        e.settings["two_phase"] = json!(true);
        e.settings["vote_window"] = json!(10);
        e.settings["interval"] = json!(10);
        let reward = |user: &str| {
            let mut m = chat(user, "");
            m.kind = Some("reward".into());
            m.reward_title = Some("rapid fire".into());
            m
        };
        e.handle_chat(&reward("ana"));
        assert_eq!(e.pending_events(), 0, "sin empezar no se guarda");
        assert!(e.start());
        run(&mut e, 10);
        assert_eq!(e.phase, "cooldown");
        e.handle_chat(&reward("ana"));
        assert_eq!((e.phase.as_str(), e.pending_events()), ("cooldown", 1));
        for _ in 0..30 {
            run(&mut e, 1);
            if e.phase == "rapid_fire" {
                break;
            }
        }
        assert_eq!((e.phase.as_str(), e.pending_events()), ("rapid_fire", 0), "los puntos gastados no se pierden");
    }

    #[test]
    fn el_fuego_rapido_lanza_efectos_y_termina() {
        let mut e = engine();
        e.settings["rapid_fire_seconds"] = json!(5);
        e.start();
        assert!(e.trigger_rapid_fire());
        run(&mut e, 2);
        assert!(!e.take_fired().is_empty());
        run(&mut e, 3);
        assert_eq!(e.phase, "cooldown");
        assert!(!e.trigger_rapid_fire());
    }

    #[test]
    fn el_juego_recibe_la_votacion_y_el_tiempo() {
        let mut e = engine();
        e.start();
        let sent = e.take_outgoing();
        assert!(sent.iter().any(|m| m["type"] == "votes" && m["data"]["pickedChoice"] == -1));
        assert!(sent.iter().any(|m| m["type"] == "time"));
        e.on_game_message(&json!({ "type": "request_viewer_name" }));
        assert_eq!(e.take_outgoing()[0]["data"]["name"], "Alguien del chat");
    }

    #[test]
    fn lee_y_cambia_el_archivo_del_mod() {
        let text = "# puerto\nGUIWebsocketPort = 42069\nChatroomId = 123\nDrawVotesOnTop = false\n";
        let config = read_mod_config(text);
        assert_eq!((config.port, config.chatroom_id), (Some(42069), Some(123)));
        assert_eq!(config.drawing, vec![("DrawVotesOnTop".to_string(), false)]);
        let next = replace_mod_values(text, &[("ChatroomId", "0".to_string())]).unwrap();
        assert!(next.contains("ChatroomId = 0") && next.starts_with("# puerto"));
        assert!(replace_mod_values(text, &[("Nada", "1".to_string())]).is_none());
    }

    #[test]
    fn revisa_la_instalacion_de_rdr2() {
        let check = Rdr2Check { game_found: true, scripthook: true, asi_loader: true, mod_installed: true, mod_up_to_date: true, config: json!({ "port": 1000 }) };
        assert_eq!(check.problems(9149), vec!["el mod usa el puerto 1000 y la app el 9149".to_string()]);
        assert_eq!(Rdr2Check::default().problems(9149).len(), 1);
    }
}
