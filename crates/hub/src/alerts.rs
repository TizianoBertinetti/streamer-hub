//! Alertas del stream (follows, subs, regalos, bits, donaciones, raids). Port de `backend/alerts.js`:
//! un solo lugar normaliza cada evento que va al overlay de Alertas (`stream_event`) y al chat
//! (`chat_alert`).

use serde::Serialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const ALERT_TYPES: [&str; 8] = ["follow", "sub", "resub", "gift", "bits", "donation", "raid", "other"];

/// La carpeta de los sonidos e imágenes propios de las alertas, dentro de los datos de la app.
pub fn custom_dir(store: &Path) -> PathBuf {
    store.join("backend").join("public_alerts").join("custom")
}

/// Un evento antes de normalizar: lo arma cada plataforma.
#[derive(Debug, Clone, Default)]
pub struct AlertInput {
    pub kind: &'static str,
    pub platform: &'static str,
    pub username: String,
    pub amount: Option<f64>,
    pub amount_text: String,
    pub title: String,
    pub message: String,
    pub image_url: String,
}

/// `stream_event` / `chat_alert`, con los campos que leen los overlays.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Alert {
    #[serde(rename = "type")]
    pub kind: String,
    pub platform: String,
    pub username: String,
    pub amount: f64,
    pub amount_text: String,
    pub title: String,
    pub message: String,
    pub image_url: String,
}

/// Monto explícito (aunque sea 0), nunca negativo; sin número válido, 1.
pub fn parse_amount(raw: Option<f64>) -> f64 {
    match raw {
        Some(n) if n.is_finite() => n.max(0.0),
        _ => 1.0,
    }
}

/// Lo mismo desde texto ("42", "-10", "", "invalido").
pub fn parse_amount_text(raw: &str) -> f64 {
    if raw.trim().is_empty() {
        return 1.0;
    }
    parse_amount(raw.trim().parse::<f64>().ok())
}

fn cut(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

pub fn format(ev: AlertInput) -> Alert {
    let kind = if ALERT_TYPES.contains(&ev.kind) { ev.kind } else { "other" };
    let username = if ev.username.is_empty() { "Alguien".to_string() } else { ev.username };
    Alert {
        kind: kind.to_string(),
        platform: ev.platform.to_string(),
        username: cut(&username, 60),
        amount: parse_amount(ev.amount),
        amount_text: cut(&ev.amount_text, 30),
        title: cut(&ev.title, 200),
        message: cut(ev.message.trim(), 300),
        image_url: if ev.image_url.starts_with("https://") { ev.image_url } else { String::new() },
    }
}

/// Un archivo copiado por la app a la carpeta `custom/`, sin subir de carpeta.
fn is_custom(path: &str) -> bool {
    path.strip_prefix("custom/").is_some_and(|name| !name.is_empty() && !name.contains(['/', '\\']) && !name.contains(".."))
}

/// Valida un ajuste general del overlay. `None`: clave desconocida o valor de otro tipo.
pub fn clean_alert_setting(key: &str, value: &Value) -> Option<Value> {
    let int = |min: i64, max: i64| value.as_i64().map(|n| json!(n.clamp(min, max)));
    let one_of = |options: &[&str]| value.as_str().filter(|v| options.contains(v)).map(|v| json!(v));
    match key {
        "enabled" | "sound_enabled" | "show_message" | "show_footer" => value.as_bool().map(Value::Bool),
        "duration" => int(2, 30),
        "volume" => int(0, 100),
        "scale" => int(50, 200),
        "style" => one_of(&["washi", "urushi"]),
        "animation" => one_of(&["stamp", "fade", "slide"]),
        "position" => one_of(&["top", "center", "bottom"]),
        "signature" => value.as_str().map(|s| json!(cut(s.trim(), 60))),
        "platforms" => value.is_object().then(|| value.clone()),
        // El sonido original o uno propio
        "sound_file" => value.as_str().filter(|s| *s == "alert.wav" || is_custom(s)).map(|s| json!(s)),
        _ => None,
    }
}

/// Valida lo que se guarda por tipo de evento.
pub fn clean_alert_type(group: &str, value: &Value) -> Option<Value> {
    let int = |min: i64, max: i64| value.as_i64().map(|n| json!(n.clamp(min, max)));
    match group {
        "types" => value.as_bool().map(Value::Bool),
        "seals" => value.as_str().map(|s| json!(cut(s.trim(), 2))),
        "colors" => value.as_str().filter(|c| ["shu", "beni", "ai", "tokiwa", "kin", "murasaki", "sumi"].contains(c)).map(|c| json!(c)),
        "texts" => value.as_str().map(|s| json!(cut(s.trim(), 200))),
        // El overlay solo carga imágenes propias o de https
        "images" => value.as_str().filter(|s| s.is_empty() || s.starts_with("https://") || is_custom(s)).map(|s| json!(s)),
        // Vacío: el sonido general. «none»: sin sonido
        "sounds" => value.as_str().filter(|s| s.is_empty() || *s == "none" || is_custom(s)).map(|s| json!(s)),
        "durations" => int(0, 60),
        "mins" => int(1, 1_000_000),
        _ => None,
    }
}

fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// Evento de prueba con datos creíbles para cada tipo (`sample_event` de alerts_ui.py).
pub fn sample_event(kind: &'static str, platform: &'static str, user: &str, amount: u32, message: &str) -> AlertInput {
    let name = match platform {
        "tiktok" => "TikTok",
        "youtube" => "YouTube",
        "kick" => "Kick",
        _ => "Twitch",
    };
    let n = f64::from(amount);
    let or = |fallback: &str| if message.trim().is_empty() { fallback.to_string() } else { message.to_string() };
    let mut event = AlertInput { kind, platform, username: user.to_string(), amount: Some(n), message: message.to_string(), ..Default::default() };
    match kind {
        "sub" => event.title = format!("¡Se suscribió en {name}!"),
        "resub" => {
            event.title = format!("¡{amount} meses de suscripción!");
            event.message = or("¡Feliz de seguir acá!");
        }
        "follow" => event.title = format!("¡Nuevo follow en {name}!"),
        "gift" => event.title = format!("¡Regaló {amount} suscripciones a la comunidad!"),
        "bits" => {
            event.amount = Some(n * 100.0);
            event.title = format!("¡Envió {} bits!", u64::from(amount) * 100);
            event.message = or("Para el próximo juego");
        }
        "donation" => {
            event.platform = "youtube";
            event.amount = Some(n * 1000.0);
            event.amount_text = format!("ARS {}", thousands(u64::from(amount) * 1000));
            event.title = "¡Envió un Super Chat!".into();
            event.message = or("¡Gracias por el stream!");
        }
        "raid" => {
            event.amount = Some(n * 10.0);
            event.title = format!("¡Raid de {} espectadores!", u64::from(amount) * 10);
        }
        _ => event.title = "¡Canjeó una recompensa!".into(),
    }
    event
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_ajustes_del_overlay_se_validan() {
        assert_eq!(clean_alert_setting("duration", &json!(99)), Some(json!(30)));
        assert_eq!(clean_alert_setting("scale", &json!(10)), Some(json!(50)));
        assert_eq!(clean_alert_setting("style", &json!("neon")), None);
        assert_eq!(clean_alert_setting("otra", &json!(1)), None);
        assert_eq!(clean_alert_type("seals", &json!(" ABC ")), Some(json!("AB")));
        assert_eq!(clean_alert_type("colors", &json!("rojo")), None);
        assert_eq!(clean_alert_type("images", &json!("http://inseguro/x.png")), None);
        assert_eq!(clean_alert_type("images", &json!("")), Some(json!("")));
        assert_eq!(clean_alert_type("mins", &json!(0)), Some(json!(1)));
    }

    #[test]
    fn los_eventos_de_prueba_son_como_los_de_python() {
        let bits = sample_event("bits", "twitch", "ana", 5, "");
        assert_eq!((bits.amount, bits.title.as_str(), bits.message.as_str()), (Some(500.0), "¡Envió 500 bits!", "Para el próximo juego"));
        let donation = sample_event("donation", "kick", "ana", 5, "hola");
        assert_eq!((donation.platform, donation.amount_text.as_str(), donation.message.as_str()), ("youtube", "ARS 5.000", "hola"));
        assert_eq!(sample_event("raid", "kick", "ana", 3, "").title, "¡Raid de 30 espectadores!");
        assert_eq!(sample_event("sub", "tiktok", "ana", 1, "").title, "¡Se suscribió en TikTok!");
        assert_eq!(thousands(1_234_567), "1.234.567");
    }

    #[test]
    fn respeta_el_0_explicito() {
        assert_eq!(parse_amount(Some(0.0)), 0.0);
        assert_eq!(parse_amount_text("0"), 0.0);
    }

    #[test]
    fn parsea_positivos_y_limita_negativos() {
        assert_eq!(parse_amount(Some(5.0)), 5.0);
        assert_eq!(parse_amount_text("42"), 42.0);
        assert_eq!(parse_amount(Some(10.5)), 10.5);
        assert_eq!(parse_amount(Some(-5.0)), 0.0);
        assert_eq!(parse_amount_text("-10"), 0.0);
    }

    #[test]
    fn sin_numero_valido_usa_1() {
        assert_eq!(parse_amount(None), 1.0);
        assert_eq!(parse_amount_text(""), 1.0);
        assert_eq!(parse_amount_text("invalido"), 1.0);
        assert_eq!(parse_amount(Some(f64::NAN)), 1.0);
        assert_eq!(parse_amount(Some(f64::INFINITY)), 1.0);
    }

    #[test]
    fn raid_de_0_espectadores() {
        let a = format(AlertInput {
            kind: "raid",
            platform: "twitch",
            username: "streamer".into(),
            amount: Some(0.0),
            title: "¡Raid de 0 espectadores!".into(),
            ..Default::default()
        });
        assert_eq!((a.kind.as_str(), a.platform.as_str(), a.amount), ("raid", "twitch", 0.0));
        assert_eq!(a.title, "¡Raid de 0 espectadores!");
    }

    #[test]
    fn valores_por_defecto_y_recortes() {
        let a = format(AlertInput {
            kind: "tipo_desconocido",
            username: "a".repeat(100),
            title: "b".repeat(300),
            message: "  c".repeat(200),
            amount_text: "d".repeat(50),
            image_url: "http://inseguro.com/img.png".into(),
            ..Default::default()
        });
        assert_eq!(a.kind, "other");
        assert_eq!(a.amount, 1.0);
        assert_eq!(a.username.chars().count(), 60);
        assert_eq!(a.title.chars().count(), 200);
        assert_eq!(a.message.chars().count(), 300);
        assert_eq!(a.amount_text.chars().count(), 30);
        assert_eq!(a.image_url, "");
    }

    #[test]
    fn acepta_imagen_https_y_nombre_por_defecto() {
        let a = format(AlertInput { image_url: "https://cdn.example.com/e.png".into(), ..Default::default() });
        assert_eq!(a.image_url, "https://cdn.example.com/e.png");
        assert_eq!(a.username, "Alguien");
    }

    #[test]
    fn se_serializa_como_lo_leen_los_overlays() {
        let v = serde_json::to_value(format(AlertInput { kind: "bits", amount_text: "100".into(), ..Default::default() })).unwrap();
        assert_eq!(v["type"], "bits");
        assert_eq!(v["amountText"], "100");
        assert!(v.get("imageUrl").is_some());
    }
}
