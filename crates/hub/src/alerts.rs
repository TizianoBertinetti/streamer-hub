//! Alertas del stream (follows, subs, regalos, bits, donaciones, raids). Port de `backend/alerts.js`:
//! un solo lugar normaliza cada evento que va al overlay de Alertas (`stream_event`) y al chat
//! (`chat_alert`).

use serde::Serialize;

pub const ALERT_TYPES: [&str; 8] = ["follow", "sub", "resub", "gift", "bits", "donation", "raid", "other"];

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

#[cfg(test)]
mod tests {
    use super::*;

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
