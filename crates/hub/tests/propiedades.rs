//! Reglas que tienen que valer con cualquier texto: lo que escribe el chat y lo que mandan las plataformas no lo
//! controla la app. Cada prueba arma cientos de casos y, si uno falla, lo achica hasta el más simple.

use hub::{aichar, canvas, casino, chaos, chat_look, chat_style, clip_sources, clip_subs, commands, community, config, emotes, events, kick, tiktok, tts, twitch, update, videoshare, youtube};
use proptest::prelude::*;
use serde_json::{json, Value};

/// Cualquier JSON chico, para lo que llega de una plataforma o de un archivo tocado a mano.
fn any_json() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![Just(Value::Null), any::<bool>().prop_map(Value::from), any::<i64>().prop_map(Value::from), any::<f64>().prop_map(Value::from), ".{0,20}".prop_map(Value::from)];
    leaf.prop_recursive(4, 40, 6, |inner| prop_oneof![prop::collection::vec(inner.clone(), 0..6).prop_map(Value::from), prop::collection::hash_map("[a-zA-Z_]{1,12}", inner, 0..6).prop_map(|m| Value::Object(m.into_iter().collect()))])
}

/// Texto que se parece a lo que entienden los lectores, con basura en el medio.
fn almost(pieces: &'static [&'static str]) -> impl Strategy<Value = String> {
    prop::collection::vec(prop_oneof![3 => prop::sample::select(pieces).prop_map(str::to_string), 1 => ".{0,12}"], 0..14).prop_map(|parts| parts.concat())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 300, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn ningun_texto_rompe_a_los_lectores(text in "(?s).{0,200}") {
        let _ = (chaos::parse_vote(&text), chaos::parse_effects(&text), chaos::read_mod_config(&text), casino::parse_bet(&text), emotes::parse_7tv_link(&text));
        let _ = (videoshare::parse_start(&text), videoshare::parse_clock(&text), videoshare::parse_youtube_page(&text), videoshare::parse_youtube_search(&text));
        let _ = (youtube::parse_money(&text), youtube::options_from_page(&text), youtube::live_url(&text), tiktok::room_from_page(&text), tiktok::normalize_user(&text), tiktok::cookie_pair(&text));
        let _ = (kick::channel_name(&text), events::channel_name(&text, "twitch.tv"), events::string_to_color(&text), chat_style::safe_name(&text), clip_sources::clean_slug(&text));
        let _ = (commands::clean_name(&text), commands::clean_reply(&text), community::split_question(&text), tts::clean_voice_command(&text), tts::short_voice_name(&text), tts::format_template(&text, &[("a", "b".to_string())]));
    }

    #[test]
    fn un_mensaje_de_twitch_roto_no_corta_el_chat(line in almost(&["@badges=subscriber/12;", "color=#FF0000;", "emotes=25:0-4;", "id=1;", " ", ":ana!ana@ana.tmi.twitch.tv", "PRIVMSG", "#canal", " :", "hola", "\\s", "\u{1}ACTION", "="])) {
        let _ = twitch::parse_line(&line);
    }

    #[test]
    fn una_lista_de_video_rota_da_pedazos_validos(text in almost(&["#EXTM3U\n", "#EXTINF:inf,\n", "#EXTINF:nan,\n", "#EXTINF:-3,\n", "#EXTINF:2.0,\n", "#EXTINF:abc,\n", "a.ts\n", "#EXT-X-PROGRAM-DATE-TIME:2026-12-25T10:00:00.000Z\n", "#EXT-X-TARGETDURATION:2\n", "#EXT-X-TARGETDURATION:-1\n", "#EXT-X-TARGETDURATION:inf\n", "#EXT-X-ENDLIST\n", "#EXT-X-STREAM-INF:BANDWIDTH=1,RESOLUTION=1x1\n", "\r\n"])) {
        let text = format!("#EXT-X-MEDIA-SEQUENCE:5\n{text}");
        let _ = clip_sources::parse_master(&text, "https://a.b/c/lista.m3u8");
        let (segments, target, _) = clip_sources::parse_media(&text, "https://a.b/c/lista.m3u8");
        prop_assert!(segments.iter().all(|s| s.duration.is_finite() && s.duration >= 0.0));
        prop_assert!(target.is_finite() && target >= 0.0);
        prop_assert!(segments.windows(2).all(|pair| pair[0].seq < pair[1].seq));
    }

    #[test]
    fn bytes_sueltos_no_rompen_tiktok(bytes in prop::collection::vec(any::<u8>(), 0..300)) {
        let _ = tiktok::decode_frame(&bytes);
    }

    #[test]
    fn cualquier_json_queda_en_un_ajuste_valido(value in any_json()) {
        let _ = (youtube::parse_chat(&value), tiktok::room_from_api(&value), tts::merge_settings(Some(&value)), update::newer_release("0.1.0", &value));
        // Acomodar algo ya acomodado no lo cambia: si no, cada guardado movería la escena
        let scene = canvas::normalize(&value);
        prop_assert_eq!(&canvas::normalize(&scene), &scene);
        let defaults = chat_look::default_settings(None);
        let look = chat_look::normalize(&value, &defaults);
        prop_assert_eq!(&chat_look::normalize(&look, &defaults), &look);
    }

    #[test]
    fn la_censura_no_deja_pasar_la_palabra(before in "[a-zñáé ]{0,20}", after in "[a-zñáé ]{0,20}", word in "[a-zñáéíóú]{3,10}") {
        let banned = [word.clone()];
        let text = format!("{before} {} {after}", word.to_uppercase());
        prop_assert!(aichar::banned_hit(&text, &banned).is_some());
        let clean = aichar::bleep(&text, &banned);
        prop_assert!(!clean.split_whitespace().any(|w| w.to_lowercase() == word), "{clean}");
    }

    #[test]
    fn la_respuesta_limpia_respeta_el_largo(text in "(?s).{0,300}", max in 20usize..200) {
        prop_assert!(aichar::clean_reply(&text, max).chars().count() <= max + 1);
    }

    #[test]
    fn los_reemplazos_se_escriben_y_se_leen_igual(pairs in prop::collection::btree_map("[a-z+]{1,8}", "[a-z]([a-z ]{0,6}[a-z])?", 0..6)) {
        let value = json!(pairs);
        prop_assert_eq!(tts::parse_replacements(&tts::replacements_text(&value)), value);
    }

    #[test]
    fn un_voto_solo_vale_si_es_un_numero_solo(n in 1usize..=9, junk in "[a-z]{1,8}") {
        prop_assert_eq!(chaos::parse_vote(&format!(" {n} ")), chaos::parse_vote(&n.to_string()));
        let with_words = format!("{n} {junk}");
        prop_assert_eq!(chaos::parse_vote(&with_words), None);
    }

    #[test]
    fn cambiar_un_valor_del_mod_deja_lo_demas_igual(port in 1i64..65000, room in 0i64..1_000_000, next in 0i64..1_000_000, comment in "[a-z ]{0,20}") {
        let text = format!("# {comment}\n[Chaos]\nGUIWebsocketPort = {port}\nChatroomId = {room} # sala\n");
        let changed = chaos::replace_mod_values(&text, &[("ChatroomId", next.to_string())]).unwrap();
        prop_assert_eq!(&changed, &text.replace(&format!("ChatroomId = {room} #"), &format!("ChatroomId = {next} #")));
        let read = chaos::read_mod_config(&changed);
        prop_assert_eq!((read.port, read.chatroom_id), (Some(port), Some(next)));
    }

    #[test]
    fn una_apuesta_reconocida_siempre_tiene_nombre_y_se_puede_ganar(text in "[a-zA-Z0-9 ]{1,10}") {
        if let Some(bet) = casino::parse_bet(&text) {
            prop_assert!(!casino::bet_label(&bet).is_empty());
            prop_assert!((0..=36).any(|n| casino::bet_wins(&bet, n)), "{bet}");
            prop_assert!((0..=36).any(|n| !casino::bet_wins(&bet, n)), "{bet}");
        }
    }

    #[test]
    fn la_hora_de_los_subtitulos_nunca_retrocede(a in 0.0f64..20_000.0, step in 0.01f64..100.0) {
        prop_assert!(clip_subs::ass_time(a) <= clip_subs::ass_time(a + step));
    }

    #[test]
    fn los_filtros_preparados_no_ocultan_a_quien_no_esta(user in "[a-z]{1,10}", words in "[a-z ,]{0,30}") {
        let message = events::ChatMessage { username: user.clone(), message: "123".into(), ..blank() };
        let filters = config::ChatFilters { hide_commands: true, hidden_users: words.clone(), hidden_words: words.clone() };
        let listed = words.split(',').any(|w| w.trim() == user);
        prop_assert_eq!(filters.prepare().hides(&message), listed);
    }
}

fn blank() -> events::ChatMessage {
    serde_json::from_value(json!({ "platform": "kick", "username": "", "color": "", "message": "" })).expect("un mensaje vacío")
}
