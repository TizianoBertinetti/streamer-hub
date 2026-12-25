//! Las reglas del motor que la prueba de mutación mostró sin vigilar: niveles, sorteos, eventos y lo que se le
//! manda al juego. Los sorteos usan una semilla fija, así que siempre dan lo mismo.

use super::*;
use crate::alerts::{format as alert, AlertInput};
use crate::events::Platform;
use std::collections::HashMap;

/// Efectos con todos sus datos puestos: las pruebas no dependen de las listas de fábrica.
const LIST: &str = r#"[
    {"id":"e_suave","name":"Suave","category":"A","severity":"suave","rarity":"comun","instant":false},
    {"id":"e_normal","name":"Normal","category":"A","severity":"normal","rarity":"comun","instant":false},
    {"id":"e_fuerte","name":"Fuerte","category":"B","severity":"fuerte","rarity":"raro","instant":false},
    {"id":"e_extremo","name":"Extremo","category":"B","severity":"extremo","rarity":"muy_raro","instant":true}
]"#;

fn engine_of(game: &str) -> Chaos {
    let mut settings = default_settings();
    settings["game"] = json!(game);
    let mut e = Chaos::new(settings, PathBuf::new());
    e.effects = parse_effects(LIST);
    e.settings["meta_chance"] = json!(0);
    e.rng = StdRng::seed_from_u64(7);
    e.connected = true;
    e
}

fn engine() -> Chaos {
    engine_of("sa")
}

fn chat(user: &str, text: &str) -> ChatMessage {
    ChatMessage::plain(Platform::Kick, user.into(), "#fff".into(), text.into(), vec![])
}

fn sent(e: &mut Chaos, kind: &str) -> Vec<Value> {
    e.take_outgoing().into_iter().filter(|m| m["type"] == kind).map(|m| m["data"].clone()).collect()
}

fn run(e: &mut Chaos, seconds: u32) {
    (0..seconds * 4).for_each(|_| e.tick());
}

fn effect(e: &Chaos, id: &str) -> Effect {
    e.effect(id).cloned().expect("está en la lista")
}

fn meta(id: &str) -> Effect {
    let (id, name, _) = META_EFFECTS.iter().find(|(k, _, _)| *k == id).expect("existe");
    Effect::meta(id, name)
}

fn logs(e: &mut Chaos) -> String {
    e.take_logs().into_iter().map(|(_, line)| line).collect::<Vec<_>>().join("\n")
}

#[test]
fn los_nombres_que_se_ven() {
    assert_eq!(["suave", "normal", "fuerte", "extremo", "otra"].map(severity_name), ["Suave", "Normal", "Fuerte", "Extremo", "Normal"]);
    assert_eq!(["comun", "raro", "muy_raro", "otra"].map(rarity_name), ["Común", "Raro", "Muy raro", "Común"]);
    assert_eq!(["voting", "cooldown", "rapid_fire", "idle"].map(phase_name), ["Votación", "Enfriamiento", "Fuego rápido", "Detenido"]);
    assert_eq!(["hidden", "inverse", "double", "lightning"].map(modifier_name), ["votos ocultos", "gana el menos votado", "doble caos", "votación relámpago"]);
    assert_eq!(["comun", "raro", "muy_raro"].map(rarity_weight), [10, 3, 1]);
    assert!(!is_instant_id("effect_algo_que_no_esta"));
}

#[test]
fn el_texto_del_juego_queda_en_ascii() {
    let table = [("áàâäã", "aaaaa"), ("éèêë", "eeee"), ("íìîï", "iiii"), ("óòôöõ", "ooooo"), ("úùûü", "uuuu"), ("ÁÀÂÄÃ", "AAAAA"), ("ÉÈÊË", "EEEE"), ("ÍÌÎÏ", "IIII"), ("ÓÒÔÖÕ", "OOOOO"), ("ÚÙÛÜ", "UUUU")];
    for (from, to) in table {
        assert_eq!(game_text(from), to);
    }
    assert_eq!(game_text("ñÑ çÇ «a» “b” ‘c’ d… e·f–g—h~i"), "niNi cC \"a\" \"b\" 'c' d... e-f-g-h-i");
    assert_eq!(game_text("a\tb\u{a0}c ¿hola? ¡sí! 🎲日本"), "a b c hola? si! ");
}

#[test]
fn una_lista_de_efectos_con_datos_raros() {
    let list = parse_effects(r#"[{"id":" a ","name":""},{"id":"arma_x","name":"Arma","category":"Otros"},{"id":"c","name":"C","category":"Propia","severity":"enorme","rarity":"nunca"},{"name":"sin id"}]"#);
    assert_eq!(list.iter().map(|e| (e.id.as_str(), e.name.as_str(), e.category.as_str())).collect::<Vec<_>>(), [("a", "a", "Varios"), ("arma_x", "Arma", "Armas"), ("c", "C", "Propia")]);
    assert_eq!((list[2].severity.clone(), list[2].rarity.clone()), (None, None), "un nivel que no existe se ignora");
    assert!(list.iter().all(|e| e.enabled && !e.is_meta()));
    assert!(parse_effects("{ roto").is_empty());
    assert!(meta("meta_double").is_meta() && meta("meta_double").category == "Meta");
}

#[test]
fn prender_y_apagar_un_efecto() {
    let mut e = engine();
    assert!(e.is_enabled("e_suave"));
    e.set_effect_enabled("e_suave", false);
    assert!(!e.is_enabled("e_suave") && e.is_enabled("e_normal"));
    assert_eq!(e.enabled_effects().len(), 3);
    e.set_effect_enabled("e_suave", true);
    assert!(e.is_enabled("e_suave"));
}

#[test]
fn los_niveles_cambian_y_vuelven_a_los_de_fabrica() {
    let mut e = engine();
    assert_eq!((e.severity_of("e_fuerte"), e.rarity_of("e_fuerte")), ("fuerte".into(), "raro".into()));
    assert!(e.is_instant("e_extremo") && !e.is_instant("e_suave"));
    e.set_effect_level("e_fuerte", Some("suave"), Some("muy_raro"));
    assert_eq!((e.severity_of("e_fuerte"), e.rarity_of("e_fuerte")), ("suave".into(), "muy_raro".into()));
    // Volver uno solo a su valor no borra el otro
    e.set_effect_level("e_fuerte", None, Some("raro"));
    assert_eq!(e.level_override("e_fuerte"), &json!({ "severity": "suave" }));
    e.set_effect_level("e_suave", Some("extremo"), None);
    e.reset_effect_levels("e_fuerte");
    assert!(e.level_override("e_fuerte").is_null());
    assert_eq!(e.severity_of("e_suave"), "extremo");
    // Un nivel inventado en el archivo no cuenta
    e.settings["effect_overrides"] = json!({ "e_normal": { "severity": "enorme", "rarity": "nunca" } });
    assert_eq!((e.severity_of("e_normal"), e.rarity_of("e_normal")), ("normal".into(), "comun".into()));
}

#[test]
fn cuanto_dura_cada_gravedad() {
    let mut e = engine();
    assert_eq!(["suave", "normal", "fuerte", "extremo", "otra"].map(|s| e.severity_seconds(s)), [60, 45, 30, 20, 30]);
    e.settings["severity_seconds"] = json!({ "suave": 12, "normal": 0, "fuerte": -5 });
    assert_eq!(["suave", "normal", "fuerte"].map(|s| e.severity_seconds(s)), [12, 45, 30], "cero o menos vuelve al de fábrica");
    let suave = effect(&e, "e_suave");
    assert_eq!(e.duration_ms(&suave), 12_000);
}

#[test]
fn lo_comun_sale_mas_que_lo_raro() {
    let mut e = engine();
    let mut count: HashMap<String, u32> = HashMap::new();
    for _ in 0..6000 {
        *count.entry(e.pick(1, None, false)[0].id.clone()).or_default() += 1;
    }
    // Pesos 10, 10, 3 y 1 sobre 24: 2500, 2500, 750 y 250
    for (id, expected) in [("e_suave", 2500), ("e_normal", 2500), ("e_fuerte", 750), ("e_extremo", 250)] {
        let got = count[id];
        assert!(got.abs_diff(expected) < expected / 5 + 20, "{id}: {got} en vez de {expected}");
    }
}

#[test]
fn una_ronda_no_repite_los_efectos_recientes() {
    let mut e = engine();
    e.remember(HashSet::from(["e_suave".to_string()]));
    for _ in 0..40 {
        let ids: BTreeSet<String> = e.pick(3, None, true).into_iter().map(|x| x.id).collect();
        assert_eq!(ids, BTreeSet::from(["e_normal".into(), "e_fuerte".into(), "e_extremo".into()]));
    }
    // Si no alcanza con los que faltan salir, se repite antes que ofrecer menos
    e.remember(HashSet::from(["e_normal".to_string()]));
    assert_eq!(e.pick(3, None, true).len(), 3);
}

#[test]
fn se_acuerda_de_las_rondas_que_dicen_los_ajustes() {
    let mut e = engine();
    e.settings["no_repeat_rounds"] = json!(2);
    (0..5).for_each(|i| e.remember(HashSet::from([i.to_string()])));
    assert_eq!(e.recent.iter().flatten().cloned().collect::<Vec<_>>(), ["3", "4"]);
}

#[test]
fn las_reglas_especiales_apagadas_no_salen() {
    let mut e = engine();
    e.settings["meta_disabled"] = json!(["meta_hidden", "meta_triple"]);
    assert_eq!(e.enabled_meta().iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["meta_inverse", "meta_double", "meta_lightning"]);
}

#[test]
fn cuando_aparece_una_regla_especial_en_la_votacion() {
    let with_meta = |chance: i64, source: &str, modifier: Option<&str>| {
        let mut e = engine();
        e.settings["meta_chance"] = json!(chance);
        e.settings["vote_source"] = json!(source);
        e.next_modifiers.extend(modifier.map(str::to_string));
        e.start_round();
        assert_eq!(e.options.len(), 3);
        assert!(e.recent[0].iter().all(|id| !id.starts_with("meta_")));
        e.options.iter().filter(|o| o.is_meta()).count()
    };
    assert_eq!(with_meta(100, "app", None), 1);
    assert_eq!(with_meta(0, "app", None), 0);
    assert_eq!(with_meta(100, "mod", None), 0, "el mod no las conoce");
    assert_eq!(with_meta(100, "app", Some("inverse")), 0, "no se encadenan");
    let mut e = engine();
    e.settings["meta_chance"] = json!(30);
    let seen = (0..1000).filter(|_| {
        e.next_modifiers.clear();
        e.start_round();
        e.options.iter().any(Effect::is_meta)
    });
    let seen = seen.count();
    assert!((230..=370).contains(&seen), "{seen} de 1000 con 30 %");
}

#[test]
fn que_hace_cada_regla_especial() {
    let mut e = engine();
    e.start();
    e.take_outgoing();
    e.apply_meta(&meta("meta_lightning"), "Chat");
    assert_eq!(sent(&mut e, "effect")[0]["effectID"], EMPTY_EFFECT_ID);
    assert_eq!(e.last_effect, "Votación relámpago");
    assert_eq!(e.next_modifiers, BTreeSet::from(["lightning".to_string()]).into_iter().collect());
    e.start_round();
    assert_eq!((e.time_left, e.next_modifiers.len()), (LIGHTNING_SECONDS, 0));
    e.take_outgoing();
    e.apply_meta(&meta("meta_triple"), "Chat");
    let fired = sent(&mut e, "effect");
    assert_eq!(fired.len(), 4, "el cartel y tres efectos");
    assert!(e.next_modifiers.is_empty());
}

#[test]
fn hacen_falta_tres_y_con_tres_alcanza() {
    let mut e = engine();
    e.effects.truncate(3);
    assert!(e.start());
}

#[test]
fn si_falla_la_conexion_se_detiene_y_avisa() {
    let mut e = engine();
    e.start();
    e.take_logs();
    e.link_failed("puerto ocupado".into());
    assert!(!e.running() && logs(&mut e).contains("puerto ocupado"));
    e.link_rejected("otra página".into());
    assert!(logs(&mut e).contains("otra página"));
}

#[test]
fn avisa_una_sola_vez_que_algo_cambio() {
    let mut e = engine();
    e.start();
    assert!(e.take_changed());
    assert!(!e.take_changed());
}

#[test]
fn el_tiempo_va_en_la_unidad_de_cada_juego_y_con_su_cartel() {
    for (game, unit) in [("sa", 1000), ("rdr2", 1)] {
        let mut e = engine_of(game);
        for (phase, label) in [("voting", "Votación"), ("cooldown", "Próxima votación"), ("rapid_fire", "Fuego rápido")] {
            e.set_phase(phase, 8);
            e.send_time();
            let time = sent(&mut e, "time").remove(0);
            let label = if game == "sa" { game_text(label) } else { label.to_string() };
            assert_eq!(time, json!({ "remaining": 8 * unit, "cooldown": 8 * unit, "mode": label, "rapidFire": phase == "rapid_fire" }));
        }
    }
}

#[test]
fn los_ganadores_se_marcan_en_el_juego() {
    let mut e = engine();
    e.start();
    e.finish_vote();
    e.picked = vec![0, 2];
    e.set_phase("cooldown", 5);
    e.take_outgoing();
    e.refresh_game_voting();
    assert_eq!(sent(&mut e, "votes")[0]["pickedChoice"], 0b101);
    // Sin ganador todavía, o si cuenta el mod, no hay nada para marcar
    e.settings["vote_source"] = json!("mod");
    e.refresh_game_voting();
    e.settings["vote_source"] = json!("app");
    e.picked.clear();
    e.refresh_game_voting();
    e.phase = "rapid_fire".into();
    e.picked = vec![1];
    e.refresh_game_voting();
    assert!(sent(&mut e, "votes").is_empty());
}

#[test]
fn los_votos_ocultos_se_muestran_al_terminar() {
    let mut e = engine();
    e.start();
    e.votes = [4, 0, 0];
    e.take_outgoing();
    e.modifiers.insert("hidden".into());
    e.send_votes(VOTE_UNDETERMINED);
    e.send_votes(1);
    let votes: Vec<Value> = sent(&mut e, "votes").into_iter().map(|v| v["votes"].clone()).collect();
    assert_eq!(votes, [json!([-1, -1, -1]), json!([4, 0, 0])]);
    e.phase = "cooldown".into();
    assert!(!e.votes_hidden());
    (e.phase, e.modifiers) = ("voting".into(), Default::default());
    assert!(!e.votes_hidden());
}

#[test]
fn el_cartel_del_efecto_dice_la_gravedad_solo_si_dura() {
    let mut e = engine();
    let (suave, extremo) = (effect(&e, "e_suave"), effect(&e, "e_extremo"));
    e.fire_effect(&suave, "x", None);
    e.fire_effect(&extremo, "x", None);
    e.fire_effect(&suave, "x", Some(5000));
    let shown: Vec<(Value, Value)> = sent(&mut e, "effect").into_iter().map(|d| (d["subtext"].clone(), d["duration"].clone())).collect();
    assert_eq!(shown, [(json!("Suave - x"), json!(60_000)), (json!("x"), json!(20_000)), (json!("x"), json!(5000))]);
}

#[test]
fn lanzar_a_mano() {
    let mut e = engine();
    assert!(!e.fire_by_id("no_existe"));
    assert!(sent(&mut e, "effect").is_empty());
    assert!(e.fire_by_id("e_normal"));
    assert_eq!(sent(&mut e, "effect")[0]["effectID"], "e_normal");
}

#[test]
fn gana_el_mas_votado_y_la_proporcional_reparte() {
    let mut e = engine();
    e.start();
    e.votes = [1, 7, 2];
    assert_eq!(e.winners(), [1]);
    e.settings["vote_mode"] = json!("proportional");
    let mut wins = [0u32; 3];
    (0..4000).for_each(|_| wins[e.winners()[0]] += 1);
    for (got, expected) in wins.into_iter().zip([400u32, 2800, 800]) {
        assert!(got.abs_diff(expected) < 160, "{wins:?}");
    }
    // Con doble caos salen dos distintos, aunque uno solo tenga votos
    e.votes = [0, 3, 0];
    e.modifiers.insert("double".into());
    for _ in 0..50 {
        let two = e.winners();
        assert!(two.len() == 2 && two[0] == 1 && two[1] != 1, "{two:?}");
    }
}

#[test]
fn sin_votos_gana_cualquiera() {
    let mut e = engine();
    e.start();
    let mut wins = [0u32; 3];
    (0..3000).for_each(|_| wins[e.winners()[0]] += 1);
    assert!(wins.iter().all(|w| (800..1200).contains(w)), "{wins:?}");
    e.finish_vote();
    assert_eq!(sent(&mut e, "effect")[0]["subtext"].as_str().map(|s| s.contains("Elegido al azar")), Some(true));
}

#[test]
fn el_resultado_dice_cuantos_votos_tuvo() {
    let mut e = engine();
    e.start();
    e.handle_chat(&chat("ana", "3"));
    e.finish_vote();
    assert!(sent(&mut e, "effect")[0]["subtext"].as_str().unwrap().contains("1 de 1 votos"));
}

#[test]
fn las_dos_fases_esperan_el_intervalo() {
    let mut e = engine();
    e.settings["two_phase"] = json!(true);
    e.settings["vote_window"] = json!(6);
    e.settings["interval"] = json!(12);
    e.start();
    assert_eq!(e.time_left, 6);
    run(&mut e, 6);
    assert_eq!((e.phase.as_str(), e.time_left), ("cooldown", 12));
    run(&mut e, 11);
    assert_eq!(e.phase, "cooldown");
    run(&mut e, 1);
    assert_eq!(e.phase, "voting");
}

#[test]
fn el_nombre_del_chat_sale_de_los_ultimos_que_hablaron() {
    let mut e = engine();
    e.handle_chat(&chat("antes", "hola"));
    assert!(e.chatters.is_empty(), "detenido no anota a nadie");
    e.start();
    e.handle_chat(&chat(" ", "hola"));
    (0..=MAX_CHATTERS).for_each(|i| e.handle_chat(&chat(&format!("u{i}"), "hola")));
    e.handle_chat(&chat("u5", "hola"));
    assert_eq!((e.chatters.len(), e.chatters.front().unwrap().as_str(), e.chatters.back().unwrap().as_str()), (MAX_CHATTERS, "u1", "u5"));
}

#[test]
fn que_votos_cuentan() {
    let mut e = engine();
    e.handle_chat(&chat("ana", "1"));
    assert_eq!(e.votes, [0; 3], "detenido");
    e.start();
    e.settings["platforms"]["kick"] = json!(false);
    e.handle_chat(&chat("ana", "1"));
    assert_eq!(e.votes, [0; 3], "plataforma apagada");
    e.settings["platforms"]["kick"] = json!(true);
    e.options.truncate(2);
    e.handle_chat(&chat("ana", "3"));
    assert_eq!(e.votes, [0; 3], "no hay opción 3");
    e.handle_chat(&chat("ana", "2"));
    e.handle_chat(&chat("ANA", "2"));
    assert_eq!(e.votes, [0, 1, 0], "un voto por persona");
    e.settings["vote_source"] = json!("mod");
    e.handle_chat(&chat("beto", "2"));
    assert_eq!(e.votes, [0, 1, 0], "los cuenta el mod");
}

#[test]
fn que_eventos_se_encolan() {
    let event = |kind, platform, amount| alert(AlertInput { kind, platform, username: "ana".into(), amount: Some(amount), ..Default::default() });
    let queued = |change: &dyn Fn(&mut Value), kind, platform, amount| {
        let mut e = engine();
        change(&mut e.settings);
        e.start();
        e.handle_alert(&event(kind, platform, amount));
        e.pending_events()
    };
    let same = |_: &mut Value| {};
    assert_eq!(queued(&same, "sub", "kick", 1.0), 1);
    assert_eq!(queued(&same, "follow", "kick", 1.0), 0, "sin acción");
    assert_eq!((queued(&same, "bits", "twitch", 99.0), queued(&same, "bits", "twitch", 100.0)), (0, 1), "desde el mínimo");
    assert_eq!(queued(&|s| s["events"]["enabled"] = json!(false), "sub", "kick", 1.0), 0);
    assert_eq!(queued(&|s| s["platforms"]["kick"] = json!(false), "sub", "kick", 1.0), 0);
    let mut stopped = engine();
    stopped.handle_alert(&event("sub", "kick", 1.0));
    assert_eq!(stopped.pending_events(), 0);
}

#[test]
fn cada_accion_lanza_su_gravedad() {
    for (action, allowed) in [("suave", vec!["e_suave"]), ("heavy", vec!["e_fuerte", "e_extremo"])] {
        for seed in 0..25 {
            let mut e = engine();
            e.rng = StdRng::seed_from_u64(seed);
            e.start();
            e.take_outgoing();
            e.events.push_back(QueuedEvent { action: action.into(), subtext: "x".into() });
            e.run_events();
            let id = sent(&mut e, "effect")[0]["effectID"].as_str().unwrap().to_string();
            assert!(allowed.contains(&id.as_str()), "{action} lanzó {id}");
        }
    }
    // Si no hay ninguno de esa gravedad, sale cualquiera
    let mut e = engine();
    e.start();
    e.set_effect_enabled("e_suave", false);
    e.take_outgoing();
    e.events.push_back(QueuedEvent { action: "suave".into(), subtext: "x".into() });
    e.run_events();
    assert_eq!(sent(&mut e, "effect").len(), 1);
}

#[test]
fn solo_el_canje_elegido_prende_el_fuego_rapido() {
    let phase_after = |wanted: &str, title: &str| {
        let mut e = engine();
        e.settings["rapid_fire_reward"] = json!(wanted);
        e.start();
        e.handle_reward(title, "ana");
        (e.phase.clone(), e.pending_events())
    };
    assert_eq!(phase_after("Rapid Fire", " rapid fire "), ("rapid_fire".into(), 0));
    assert_eq!(phase_after("Rapid Fire", "Otro canje"), ("voting".into(), 0));
    assert_eq!(phase_after("", ""), ("voting".into(), 0));
}

#[test]
fn el_fuego_rapido_no_usa_los_efectos_que_lo_arruinan() {
    for (game, excluded, more) in [("sa", "effect_teleport_x", "effect_outfit_x"), ("rdr2", "effect_kidnap", "effect_clothes")] {
        let list = format!(r#"[{{"id":"{excluded}","name":"A"}},{{"id":"{more}","name":"B"}},{{"id":"effect_bueno","name":"C"}}]"#);
        let mut e = engine_of(game);
        e.effects = parse_effects(&list);
        e.start();
        e.trigger_rapid_fire();
        e.take_outgoing();
        run(&mut e, 14);
        let ids: BTreeSet<String> = sent(&mut e, "effect").iter().map(|d| d["effectID"].as_str().unwrap().to_string()).collect();
        assert!(!ids.contains(excluded) && ids.contains("effect_bueno"), "{ids:?}");
        assert_eq!(ids.contains(more), game == "sa");
    }
}

#[test]
fn los_votos_nuevos_se_mandan_salvo_los_ocultos() {
    let mut e = engine();
    e.start();
    e.take_outgoing();
    e.handle_chat(&chat("ana", "1"));
    e.tick();
    assert_eq!(sent(&mut e, "votes")[0]["votes"], json!([1, 0, 0]));
    e.tick();
    assert!(sent(&mut e, "votes").is_empty(), "sin votos nuevos no se repite");
    e.modifiers.insert("hidden".into());
    e.handle_chat(&chat("beto", "1"));
    e.tick();
    assert!(sent(&mut e, "votes").is_empty());
}

#[test]
fn el_saludo_del_mod_avisa_que_efectos_faltan() {
    let hello = |ids: &[&str]| {
        let mut e = engine_of("rdr2");
        let effects: Vec<Value> = ids.iter().map(|id| json!({ "id": id })).collect();
        e.on_game_message(&json!({ "type": "hello", "data": { "version": "1", "protocol": 1, "enabled": true, "effects": effects } }));
        logs(&mut e)
    };
    assert!(!hello(&[]).contains("no tiene"), "sin lista no se puede saber");
    assert!(!hello(&["e_suave", "e_normal", "e_fuerte", "e_extremo"]).contains("no tiene"));
    let missing = hello(&["e_suave", "e_normal"]);
    assert!(missing.contains("no tiene 2 efecto(s)") && missing.contains("Fuerte, Extremo") && !missing.contains('…'), "{missing}");
    for (count, cut) in [(5, false), (6, true)] {
        let mut e = engine_of("rdr2");
        e.effects = (0..count).map(|i| Effect { id: format!("x{i}"), name: format!("X{i}"), ..Default::default() }).collect();
        e.on_hello(&json!({ "protocol": 1, "effects": [{ "id": "otro" }] }));
        assert_eq!(logs(&mut e).contains('…'), cut);
    }
}

#[test]
fn al_reconectar_vuelve_a_mandar_la_votacion() {
    let mut e = engine();
    e.start();
    e.mod_enabled = Some(false);
    e.on_connection(false);
    assert_eq!(e.mod_enabled, None);
    e.take_outgoing();
    e.on_connection(true);
    let kinds: Vec<Value> = e.take_outgoing().into_iter().map(|m| m["type"].clone()).collect();
    assert_eq!(kinds, ["votes", "time"]);
    e.mod_enabled = Some(true);
    e.on_connection(true);
    assert_eq!(e.mod_enabled, Some(true));
    e.set_phase("cooldown", 5);
    e.take_outgoing();
    e.on_connection(true);
    assert!(e.take_outgoing().is_empty());
}

#[test]
fn un_nivel_nuevo_no_borra_el_de_otro_efecto() {
    let mut e = engine();
    e.set_effect_level("e_suave", Some("extremo"), None);
    e.set_effect_level("e_normal", None, Some("raro"));
    assert_eq!((e.severity_of("e_suave"), e.rarity_of("e_normal")), ("extremo".into(), "raro".into()));
}

#[test]
fn un_sorteo_suelto_puede_repetir_lo_reciente() {
    let mut e = engine();
    e.remember(HashSet::from(["e_suave".to_string()]));
    assert!((0..60).any(|_| e.pick(1, None, false)[0].id == "e_suave"));
}

#[test]
fn las_opciones_van_sin_tildes_a_gta() {
    let mut e = engine();
    e.effects.iter_mut().for_each(|x| x.name = "Explosión".into());
    e.start();
    let votes = sent(&mut e, "votes").remove(0);
    assert_eq!(votes["effects"], json!(["1. Explosion", "2. Explosion", "3. Explosion"]));
}

#[test]
fn gta_recibe_siempre_tres_opciones_y_sabe_quien_cuenta() {
    let mut e = engine();
    assert!(e.start());
    e.take_outgoing();
    e.options.truncate(2);
    for (source, counts) in [("app", false), ("mod", true)] {
        e.settings["vote_source"] = json!(source);
        e.send_votes(VOTE_UNDETERMINED);
        let votes = sent(&mut e, "votes").remove(0);
        assert_eq!((votes["effects"].as_array().map(Vec::len), votes["effectIDs"].as_array().map(Vec::len)), (Some(3), Some(3)));
        assert_eq!((&votes["effectIDs"][2], &votes["countKick"]), (&json!(""), &json!(counts)));
    }
    let mut red = engine_of("rdr2");
    assert!(red.start());
    red.take_outgoing();
    red.send_votes(VOTE_UNDETERMINED);
    assert!(sent(&mut red, "votes")[0]["countKick"].is_null());
}

#[test]
fn detener_borra_la_votacion_dibujada_en_gta() {
    let mut e = engine();
    assert!(e.start());
    e.take_outgoing();
    e.stop();
    let out = e.take_outgoing();
    let last = |kind: &str| out.iter().rev().find(|m| m["type"] == kind).expect("se manda")["data"].clone();
    assert_eq!(last("votes")["effects"], json!(["", "", ""]));
    assert_eq!((last("time")["remaining"].clone(), last("time")["mode"].clone()), (json!(0), json!("")));
}

#[test]
fn el_ganador_queda_a_la_vista_antes_de_la_ronda_siguiente() {
    let mut e = engine();
    e.settings["interval"] = json!(10);
    assert!(e.start());
    run(&mut e, 10);
    assert_eq!(e.phase, "cooldown");
    let marked: Vec<Value> = sent(&mut e, "votes");
    assert!(marked.last().is_some_and(|v| v["pickedChoice"].as_i64() > Some(0)), "lo último que ve el juego es el ganador");
    run(&mut e, RESULT_SECONDS as u32);
    assert_eq!(e.phase, "voting");
}

#[test]
fn el_mod_recibe_lo_que_dura_cada_opcion() {
    let mut e = engine();
    e.settings["vote_source"] = json!("mod");
    assert!(e.start());
    let expected: Vec<i64> = e.options.iter().map(|o| e.duration_ms(o)).collect();
    e.take_outgoing();
    e.finish_vote();
    assert_eq!(sent(&mut e, "pick_winner")[0]["durations"], json!(expected));
}

#[test]
fn los_regalos_de_tiktok_tienen_su_propio_minimo() {
    let mut e = engine();
    assert!(e.start());
    e.settings["events"]["types"]["tiktok_gift"]["min"] = json!(1);
    let gift = |platform| alert(AlertInput { kind: "gift", platform, username: "ana".into(), amount: Some(1.0), ..Default::default() });
    e.handle_alert(&gift("twitch"));
    assert_eq!(e.pending_events(), 0, "una sub regalada sigue con mínimo 5");
    e.handle_alert(&gift("tiktok"));
    assert_eq!(e.pending_events(), 1);
}

#[test]
fn un_puerto_imposible_vuelve_al_de_fabrica() {
    let mut e = engine();
    for (saved, expected) in [(70000, 42069), (-1, 42069), (80, 42069), (1025, 1025), (65535, 65535)] {
        e.settings["port"] = json!(saved);
        assert_eq!(e.port(), expected);
    }
}

#[test]
fn avisa_si_el_mod_habla_otro_protocolo() {
    let mut e = engine_of("rdr2");
    for (protocol, warns) in [(json!(1), false), (json!(2), true), (Value::Null, true)] {
        e.take_logs();
        e.on_hello(&json!({ "protocol": protocol, "effects": [] }));
        assert_eq!(logs(&mut e).contains("protocolo"), warns);
    }
}
