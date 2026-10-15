"""Gravedad y frecuencia por defecto de los efectos del Chaos Mod.

La gravedad decide cuánto dura un efecto (lo leve dura más, lo heavy menos) y la frecuencia
cuántas chances tiene de salir en una votación. El streamer puede cambiar las dos cosas por
efecto desde la app (settings["effect_overrides"]); esto es solo el punto de partida.
Los ids van sin el prefijo "effect_".
"""

from __future__ import annotations

# (clave, nombre en pantalla, segundos por defecto)
SEVERITIES = (
    ("suave", "Suave", 60),
    ("normal", "Normal", 45),
    ("fuerte", "Fuerte", 30),
    ("extremo", "Extremo", 20),
)
SEVERITY_NAMES = {k: n for k, n, _ in SEVERITIES}
DEFAULT_SEVERITY_SECONDS = {k: s for k, _, s in SEVERITIES}

# (clave, nombre, peso en el sorteo)
RARITIES = (
    ("comun", "Común", 10),
    ("raro", "Raro", 3),
    ("muy_raro", "Muy raro", 1),
)
RARITY_NAMES = {k: n for k, n, _ in RARITIES}
RARITY_WEIGHTS = {k: w for k, _, w in RARITIES}

# Cosas visuales, graciosas o que ayudan: no complican la partida, pueden durar más
_SUAVE = """
beach_theme country_traffic funhouse_theme ninja_theme always_midnight stop_game_clock timelapse
all_taxis_have_nitro black_traffic pink_traffic pride_traffic elvis_is_everywhere lock_respect_at_max
lock_sex_appeal_at_max never_get_hungry faster_clock backwards_clock all_green_lights cheap_cars
expensive_cars custom_vehicle_spawns low_lod_vehicles all_vehicles_alarmy high_pitched_audio pitch_shifter
radar_zoom_small radar_zoom_large scott_the_woz action_figures big_butts big_heads long_necks head_peds
dont_lose_your_head cough_player cough_everyone rotating_peds t_pose_peds rainbow_peds ped_wallhack
ped_rotation_backwards ped_rotation_flipped ped_rotation_continuous_x ped_rotation_continuous_y
ped_rotation_continuous_z ped_size_tiny ped_size_large ped_size_super_tiny
font_comic_sans font_mario_64 font_yakuza textures_its_morbin_time textures_counter_strike_source
textures_custom buttsbot cj101 deforestation mist night_vision thermal_vision underwater_view
very_big_font_scale too_much_information shuffle_blips add_random_blips fps_60 nothing _generic_empty
ring_ring annoying_phone_calls mate corte_de_luz
object_rotation_backwards object_rotation_flipped object_rotation_continuous_x object_rotation_continuous_y
object_rotation_continuous_z object_size_tiny object_size_large object_size_wide object_size_super_wide
object_size_tall object_size_long object_size_paper_thin object_size_flat
vehicle_size_tiny vehicle_size_super_tiny vehicle_size_large vehicle_size_wide vehicle_size_super_wide
vehicle_size_tall vehicle_size_long vehicle_size_paper_thin vehicle_size_flat
infinite_health_player max_driving_skills max_lung_capacity max_muscle max_stamina mega_punch mega_jump
hitman_level_for_all_weapons fat_player skinny_player infinite_ammo infinite_oxygen
weapon_aiming_while_driving huge_bunny_hop all_cars_have_nitro the_flash walk_on_water never_wanted
dual_wield_weapons increase_shooting_rate auto_collect_pickups unflippable_vehicles honk_boost
explosive_bullets fire_bullets one_hit_ko_everyone disarm_all_npcs remove_everyones_weapons
recruit_anyone_ak47 recruit_anyone_rockets recruit_anyone_9mm recruit_anyone_desert_eagle
recruit_anyone_super_shotgun recruit_anyone_minigun recruit_anyone_spray where_is_everybody ghost_town
"""

# Todos contra CJ, controles rotos, cámara imposible: complican de verdad
_FUERTE = """
riot_mode gangs_control_the_streets everyone_armed gang_members_everywhere cops_everywhere
give_npcs_an_rpg aggressive_drivers always_wanted respect_the_law freeze_wanted_level
inverted_controls delayed_controls drunk_player blind tunnel_vision upside_down_screen mirrored_screen
experience_the_lag quadruple_game_speed double_gravity quadruple_gravity inverted_gravity zero_gravity
earthquake very_strong_wind oil_on_roads set_everyone_on_fire spawn_fire_around_player the_firing_circus
oh_hey_tanks forced_shooting forced_aiming forced_look_behind lock_mouse disable_one_movement_key
pedal_to_the_metal minimum_speed lock_player_inside_vehicle to_drive_or_not_to_drive
swap_vehicles_on_impact beyblade carmageddon smash_n_boom cars_float_away_when_hit
your_car_floats_away_when_hit deadly_bullets_quad_dmg_everyone everybody_bleed_now disable_healing
disable_aiming disable_shooting no_shooting_allowed pacifist disable_jumping shaky_hands weapon_recoil
gun_game weapon_roulette super_low_fov quake_fov zooming_fov cinematic_vehicle_camera
vehicle_bumper_camera low_draw_distance instantly_hungry quick_sprunk_stop wasd_cheats superhot
no_need_to_hurry its_rewind_time the_mirror_dimension mirrored_world freeze_vehicle steer_bias_left
steer_bias_right swap_steering_axle insane_handling invert_vehicle_speed force_vehicle_mouse_steering
to_the_left_to_the_right turn_vehicles_around ghost_rider pop_tires_of_all_vehicles honk_vehicle
quintuple_timer_speed forceful_explosions invisible_fire invisible_vehicles wheels_only_please
no_tasks_allowed portal_guns dvd_screensaver screensaver_hud piquete
"""

# Lo más probable es que CJ muera o pierda el control: mejor que dure poco
_EXTREMO = """
one_hit_ko one_percent_death water_is_lava acid_rain galaxy_note_7 swim_like_tommy disable_swimming
walk_off random_inputs fps_15 pausing insane_gravity vehicle_one_hit_ko wanted_level_six_stars
anti_health_armor_money lets_take_a_break fake_crash
"""

# Terminan la partida, borran progreso o cortan el juego: que salgan poco
_MUY_RARO = """
death get_wasted get_busted one_percent_death reload_autosave fail_current_mission pass_current_mission
clear_all_garages void_warp teleport_to_liberty_city teleport_to_zero fake_crash anti_health_armor_money
bankrupt lets_take_a_break roll_credits
"""

_RARO = """
one_hit_ko water_is_lava acid_rain galaxy_note_7 swim_like_tommy disable_swimming walk_off random_inputs
fps_15 pausing insane_gravity vehicle_one_hit_ko wanted_level_six_stars explode_all_cars struck_by_truck
delete_all_vehicles random_teleport freefall millionaire health_armor_money infinite_health_player
colectivo
walk_on_water give_minigun give_rocket_launcher weapon_set_3 weapon_set_4 carmageddon oh_hey_tanks
"""

# Efectos de una sola vez (el mod los marca así): la duración no importa
_INSTANT = """
death get_jetpack explode_all_cars fail_current_mission fake_pass_current_mission pass_current_mission
bankrupt fake_teleport freefall get_busted get_busted_fake get_wasted_fake get_wasted millionaire
random_outfit random_teleport struck_by_truck switch_to_unarmed ir_con_repolz teleport_to_liberty_city
teleport_to_marker teleport_to_zero void_warp random_stunt_jump clear_all_garages delete_all_vehicles
delete_vehicle explode_random_vehicle autosave quicksave spawn_vehicle teleport _generic_empty
dolar_blue colectivo
"""


def _ids(block: str) -> frozenset[str]:
    return frozenset(block.split())


SUAVE, FUERTE, EXTREMO = _ids(_SUAVE), _ids(_FUERTE), _ids(_EXTREMO)
MUY_RARO, RARO, INSTANT = _ids(_MUY_RARO), _ids(_RARO), _ids(_INSTANT)

# Para efectos que no están en las listas (versiones nuevas del mod)
_SUAVE_HINTS = ("size_", "rotation_", "font_", "textures_", "_theme", "_traffic", "radar_")


def _short(effect_id: str) -> str:
    return effect_id[len("effect_"):] if effect_id.startswith("effect_") else effect_id


def default_severity(effect_id: str) -> str:
    sid = _short(effect_id)
    if sid in EXTREMO:
        return "extremo"
    if sid in FUERTE:
        return "fuerte"
    if sid in SUAVE or any(h in sid for h in _SUAVE_HINTS):
        return "suave"
    return "normal"


def default_rarity(effect_id: str) -> str:
    sid = _short(effect_id)
    if sid in MUY_RARO:
        return "muy_raro"
    if sid in RARO:
        return "raro"
    return "comun"


def is_instant(effect_id: str) -> bool:
    return _short(effect_id) in INSTANT
