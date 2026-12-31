//! Pedidos a la IA de los Personajes IA: Gemini u OpenAI (`app/aichar_llm.py`).

use serde_json::{json, Value};
use std::time::Duration;

pub const PROVIDERS: [(&str, &str); 2] = [("gemini", "Gemini"), ("openai", "OpenAI")];

/// Un modelo y lo que cuesta, en dólares por millón de tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Model {
    pub id: &'static str,
    pub input: f64,
    pub output: f64,
    /// Google deja usarlo sin pagar, con un tope por día.
    pub free: bool,
    /// Desde cuántos tokens de pedido sale el doble la entrada y una vez y media la salida.
    pub long_from: Option<usize>,
}

/// Cuándo se miraron los precios. Salen de aistudio.google.com/docs/pricing y developers.openai.com/api/docs/pricing.
pub const PRICES_CHECKED: &str = "31/12/2026";
/// Del más barato al más caro. `gemini-3.8-flash` lleva el precio que rige desde el 1/1/2027.
pub const GEMINI_MODELS: [Model; 5] = [
    Model { id: "gemini-3.1-flash-lite", input: 0.25, output: 1.5, free: true, long_from: None },
    Model { id: "gemini-3.5-flash-lite", input: 0.3, output: 2.5, free: true, long_from: None },
    Model { id: "gemini-3.8-flash", input: 1.5, output: 7.5, free: true, long_from: None },
    Model { id: "gemini-4-hydrogen", input: 1.5, output: 7.5, free: true, long_from: None },
    Model { id: "gemini-3.1-pro-preview", input: 2.0, output: 12.0, free: false, long_from: Some(200_000) },
];
pub const OPENAI_MODELS: [Model; 3] = [
    Model { id: "gpt-6-luna", input: 0.1, output: 0.5, free: false, long_from: Some(272_000) },
    Model { id: "gpt-6.1-terra", input: 1.0, output: 5.0, free: false, long_from: Some(272_000) },
    Model { id: "gpt-6.2-sol", input: 2.0, output: 10.0, free: false, long_from: Some(272_000) },
];
pub const GEMINI_DEFAULT: &str = "gemini-3.8-flash";
pub const OPENAI_DEFAULT: &str = "gpt-6-luna";
/// OpenAI ya los apagó o los apaga el 14/1/2027.
const OPENAI_RETIRED: [&str; 5] = ["gpt-4.1", "gpt-4.1-mini", "gpt-4o-mini", "gpt-5-mini", "gpt-5-mini-2025-08-07"];

impl Model {
    /// Cuánto sale un pedido, en dólares.
    pub fn cost(&self, input: usize, output: usize) -> f64 {
        let (more_in, more_out) = if self.long_from.is_some_and(|from| input > from) { (2.0, 1.5) } else { (1.0, 1.0) };
        (input as f64 * self.input * more_in + output as f64 * self.output * more_out) / 1e6
    }
}

/// Los modelos del servicio elegido.
pub fn models(cfg: &Value) -> &'static [Model] {
    if cfg["provider"] == "openai" { &OPENAI_MODELS } else { &GEMINI_MODELS }
}
const OPENAI_URL: &str = "https://api.openai.com/v1";
const TIMEOUT: Duration = Duration::from_secs(40);
const MAX_TOKENS: u32 = 400;
const LONG_MAX_TOKENS: u32 = 2048;
const MODERATION_MODEL: &str = "omni-moderation-latest";
const SAFETY: [&str; 4] = ["HARM_CATEGORY_HARASSMENT", "HARM_CATEGORY_HATE_SPEECH", "HARM_CATEGORY_SEXUALLY_EXPLICIT", "HARM_CATEGORY_DANGEROUS_CONTENT"];

/// Un renglón de la conversación.
#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    pub assistant: bool,
    pub text: String,
}

/// Los modelos que razonan no aceptan temperatura ni un tope chico de tokens.
fn openai_reasoning(model: &str) -> bool {
    let name = model.to_lowercase();
    let name = name.rsplit('/').next().unwrap_or("");
    ["o1", "o3", "o4", "gpt-5", "gpt-6"].iter().any(|prefix| name.starts_with(prefix))
}

pub fn build_gemini(system: &str, messages: &[Turn], model: &str, temperature: f64, moderate: bool) -> (String, Value) {
    let contents: Vec<Value> = messages.iter().map(|m| json!({ "role": if m.assistant { "model" } else { "user" }, "parts": [{ "text": m.text }] })).collect();
    let mut config = json!({ "temperature": temperature, "maxOutputTokens": LONG_MAX_TOKENS });
    if ["gemini-3", "gemini-4", "gemini-helium"].iter().any(|family| model.starts_with(family)) {
        config["thinkingConfig"] = json!({ "thinkingLevel": "low" });
    }
    let mut body = json!({ "systemInstruction": { "parts": [{ "text": system }] }, "contents": contents, "generationConfig": config });
    if moderate {
        body["safetySettings"] = SAFETY.iter().map(|c| json!({ "category": c, "threshold": "BLOCK_LOW_AND_ABOVE" })).collect();
    }
    (format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"), body)
}

/// El modelo elegido, o el primero de la lista si quedó uno viejo.
pub fn gemini_model(cfg: &Value) -> String {
    let model = cfg["gemini_model"].as_str().unwrap_or("").trim();
    if model.is_empty() || model.starts_with("gemini-1") || model.starts_with("gemini-2") { GEMINI_DEFAULT.to_string() } else { model.to_string() }
}

/// Lo mismo para OpenAI. Con una dirección propia el nombre lo decide ese servicio: no se toca.
pub fn openai_model(cfg: &Value) -> String {
    let model = cfg["openai_model"].as_str().unwrap_or("").trim();
    let own = !cfg["openai_base"].as_str().unwrap_or("").trim().is_empty();
    if model.is_empty() || (!own && OPENAI_RETIRED.contains(&model)) { OPENAI_DEFAULT.to_string() } else { model.to_string() }
}

fn error_text(error: &Value) -> Option<String> {
    match error {
        Value::Null => None,
        Value::Object(_) => Some(error["message"].as_str().unwrap_or("error del servicio").to_string()),
        other => Some(other.as_str().map_or_else(|| other.to_string(), str::to_string)),
    }
}

pub fn parse_gemini(data: &Value) -> Result<String, String> {
    if let Some(error) = error_text(&data["error"]) {
        return Err(error);
    }
    let Some(first) = data["candidates"].as_array().and_then(|c| c.first()) else {
        return Err(data["promptFeedback"]["blockReason"].as_str().map_or_else(|| "Gemini no respondió nada".to_string(), |r| format!("Gemini bloqueó el mensaje ({r})")));
    };
    let finish = first["finishReason"].as_str().unwrap_or("");
    if ["SAFETY", "PROHIBITED_CONTENT", "BLOCKLIST", "SPII"].contains(&finish) {
        return Err("la moderación de Gemini bloqueó la respuesta: no se dijo nada".to_string());
    }
    let text: String = first["content"]["parts"].as_array().into_iter().flatten().filter(|p| p["thought"] != true).filter_map(|p| p["text"].as_str()).collect();
    let text = text.trim();
    if text.is_empty() {
        return Err(format!("Gemini respondió vacío ({})", if finish.is_empty() { "sin motivo" } else { finish }));
    }
    Ok(text.to_string())
}

fn base_url(base: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    if base.is_empty() { OPENAI_URL.to_string() } else { base.to_string() }
}

pub fn build_openai(system: &str, messages: &[Turn], model: &str, temperature: f64, base: &str) -> (String, Value) {
    let mut list = vec![json!({ "role": "system", "content": system })];
    list.extend(messages.iter().map(|m| json!({ "role": if m.assistant { "assistant" } else { "user" }, "content": m.text })));
    let mut body = json!({ "model": model, "messages": list });
    if openai_reasoning(model) {
        body["max_completion_tokens"] = json!(LONG_MAX_TOKENS);
        if model.starts_with("gpt-6") {
            // En el chat importa contestar rápido
            body["reasoning_effort"] = json!("low");
        }
    } else {
        body["temperature"] = json!(temperature);
        body["max_completion_tokens"] = json!(MAX_TOKENS);
    }
    (format!("{}/chat/completions", base_url(base)), body)
}

pub fn parse_openai(data: &Value) -> Result<String, String> {
    if let Some(error) = error_text(&data["error"]) {
        return Err(error);
    }
    let Some(first) = data["choices"].as_array().and_then(|c| c.first()) else { return Err("OpenAI no respondió nada".to_string()) };
    let text = first["message"]["content"].as_str().unwrap_or("").trim();
    if text.is_empty() {
        return Err(format!("OpenAI respondió vacío ({})", first["finish_reason"].as_str().unwrap_or("sin motivo")));
    }
    Ok(text.to_string())
}

/// `true` si la moderación de OpenAI marcó el texto.
pub fn parse_moderation(data: &Value) -> Result<bool, String> {
    if let Some(error) = error_text(&data["error"]) {
        return Err(error);
    }
    Ok(data["results"].as_array().into_iter().flatten().any(|r| r["flagged"] == true))
}

/// El error HTTP en palabras del streamer, con el detalle original corto entre paréntesis.
pub fn http_error_text(code: u16, detail: &str) -> String {
    let low = detail.to_lowercase();
    let mut text = if code == 401 || code == 403 || low.contains("api key") || low.contains("api_key") {
        "la clave no sirve: revisala en IA y chat".to_string()
    } else if code == 404 || (low.contains("model") && (low.contains("not found") || low.contains("does not exist"))) {
        "ese modelo no existe o tu clave no lo puede usar: elegí otro en IA y chat".to_string()
    } else if code == 429 {
        "se acabó la cuota o hubo demasiados pedidos seguidos: esperá un rato o revisá tu plan".to_string()
    } else if code >= 500 {
        "el servicio de la IA está con problemas: probá en unos minutos".to_string()
    } else {
        format!("la IA rechazó el pedido (error {code})")
    };
    let detail = detail.split_whitespace().collect::<Vec<_>>().join(" ");
    if !detail.is_empty() {
        let short: String = detail.chars().take(120).collect();
        let more = if detail.chars().count() > 120 { "…" } else { "" };
        text.push_str(&format!(" ({code}: {short}{more})"));
    }
    text
}

async fn post(client: &reqwest::Client, url: &str, body: &Value, header: (&str, String)) -> Result<Value, String> {
    let response = client.post(url).header(header.0, header.1).json(body).send().await.map_err(|e| {
        if e.is_timeout() { "la IA tardó demasiado en responder".to_string() } else { "sin conexión con la IA".to_string() }
    })?;
    let status = response.status();
    let text = response.text().await.map_err(|_| "la IA cortó la respuesta".to_string())?;
    let data: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if status.is_success() {
        return Ok(data);
    }
    // Gemini a veces devuelve [{"error": ...}]
    let data = data.as_array().and_then(|l| l.first().cloned()).unwrap_or(data);
    Err(http_error_text(status.as_u16(), &error_text(&data["error"]).unwrap_or_default()))
}

/// Un pedido largo que se contesta con JSON (el guion de un video). `cfg` son los ajustes de los Personajes IA,
/// con las claves todavía cifradas: se descifran recién acá.
pub async fn complete_json(cfg: &Value, system: &str, text: &str) -> Result<String, String> {
    const LONG_TIMEOUT: Duration = Duration::from_secs(300);
    const ANSWER_TOKENS: u32 = 32_768;
    let client = reqwest::Client::builder().timeout(LONG_TIMEOUT).build().map_err(|e| e.to_string())?;
    let turns = [Turn { assistant: false, text: text.to_string() }];
    let field = |key: &str| cfg[key].as_str().unwrap_or("").trim();
    if cfg["provider"] == "openai" {
        let key = crate::secret::reveal(field("openai_key"));
        let (url, mut body) = build_openai(system, &turns, &openai_model(cfg), 0.6, field("openai_base"));
        body["max_completion_tokens"] = json!(ANSWER_TOKENS);
        if body["reasoning_effort"].is_string() {
            body["reasoning_effort"] = json!("medium");
        }
        body["response_format"] = json!({ "type": "json_object" });
        return parse_openai(&post(&client, &url, &body, ("Authorization", format!("Bearer {key}"))).await?);
    }
    let (url, mut body) = build_gemini(system, &turns, &gemini_model(cfg), 0.6, false);
    let config = &mut body["generationConfig"];
    config["maxOutputTokens"] = json!(ANSWER_TOKENS);
    config["responseMimeType"] = json!("application/json");
    if config["thinkingConfig"].is_object() {
        // Encontrar una historia en horas de charla necesita pensar un poco más que una respuesta de chat
        config["thinkingConfig"]["thinkingLevel"] = json!("medium");
    }
    parse_gemini(&post(&client, &url, &body, ("x-goog-api-key", crate::secret::reveal(field("gemini_key")))).await?)
}

/// Si ya hay una clave cargada para la IA elegida, su nombre.
pub fn ready_provider(cfg: &Value) -> Option<&'static str> {
    let (field, name) = if cfg["provider"] == "openai" { ("openai_key", "OpenAI") } else { ("gemini_key", "Gemini") };
    cfg[field].as_str().filter(|k| !k.trim().is_empty()).map(|_| name)
}

/// La respuesta de la IA según los ajustes, con las claves ya descifradas.
pub async fn complete(cfg: &Value, system: &str, messages: &[Turn]) -> Result<String, String> {
    let client = reqwest::Client::builder().timeout(TIMEOUT).build().map_err(|e| e.to_string())?;
    let temperature = cfg["temperature"].as_f64().unwrap_or(1.0);
    let moderate = cfg["moderation"].as_bool().unwrap_or(true);
    let text_of = |key: &str| cfg[key].as_str().unwrap_or("").trim().to_string();
    if cfg["provider"] == "openai" {
        let key = text_of("openai_key");
        if key.is_empty() {
            return Err("falta la clave de OpenAI (IA y chat)".to_string());
        }
        let base = text_of("openai_base");
        let auth = || ("Authorization", format!("Bearer {key}"));
        let (url, body) = build_openai(system, messages, &openai_model(cfg), temperature, &base);
        let text = parse_openai(&post(&client, &url, &body, auth()).await?)?;
        if moderate {
            // Si la moderación no anda, no se dice nada: falla cerrado
            let body = json!({ "model": MODERATION_MODEL, "input": text });
            let flagged = match post(&client, &format!("{}/moderations", base_url(&base)), &body, auth()).await {
                Ok(data) => parse_moderation(&data),
                Err(e) => Err(e),
            };
            match flagged {
                Err(e) => return Err(format!("no se pudo moderar la respuesta ({e}): no se dijo nada")),
                Ok(true) => return Err("la moderación de OpenAI bloqueó la respuesta: no se dijo nada".to_string()),
                Ok(false) => {}
            }
        }
        return Ok(text);
    }
    let key = text_of("gemini_key");
    if key.is_empty() {
        return Err("falta la clave de Gemini (IA y chat)".to_string());
    }
    let (url, body) = build_gemini(system, messages, &gemini_model(cfg), temperature, moderate);
    parse_gemini(&post(&client, &url, &body, ("x-goog-api-key", key)).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turns() -> Vec<Turn> {
        vec![Turn { assistant: false, text: "hola".into() }, Turn { assistant: true, text: "chau".into() }]
    }

    #[test]
    fn arma_el_pedido_de_gemini() {
        let (url, body) = build_gemini("sos un pato", &turns(), "gemini-3.8-flash", 1.0, true);
        assert!(url.ends_with("gemini-3.8-flash:generateContent"));
        assert_eq!(body["contents"][1]["role"], "model");
        assert_eq!(body["generationConfig"]["thinkingConfig"]["thinkingLevel"], "low");
        assert_eq!(body["safetySettings"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn los_modelos_que_razonan_no_llevan_temperatura() {
        assert!(build_openai("s", &turns(), "gpt-5-mini", 1.0, "").1.get("temperature").is_none());
        let (url, body) = build_openai("s", &turns(), "gpt-4.1-mini", 0.5, "https://otro.test/v1/");
        assert_eq!((url.as_str(), body["temperature"].as_f64()), ("https://otro.test/v1/chat/completions", Some(0.5)));
    }

    #[test]
    fn lee_las_respuestas() {
        let ok = json!({ "candidates": [{ "content": { "parts": [{ "text": "piensa", "thought": true }, { "text": " Hola " }] } }] });
        assert_eq!(parse_gemini(&ok).unwrap(), "Hola");
        assert!(parse_gemini(&json!({ "candidates": [{ "finishReason": "SAFETY" }] })).unwrap_err().contains("moderación"));
        assert_eq!(parse_openai(&json!({ "choices": [{ "message": { "content": "dale" } }] })).unwrap(), "dale");
        assert!(parse_moderation(&json!({ "results": [{ "flagged": true }] })).unwrap());
    }

    #[test]
    fn sabe_si_hay_una_clave_cargada() {
        assert_eq!(ready_provider(&json!({ "provider": "gemini", "gemini_key": "x" })), Some("Gemini"));
        assert_eq!(ready_provider(&json!({ "provider": "openai", "gemini_key": "x", "openai_key": " " })), None);
    }

    #[test]
    fn explica_los_errores() {
        assert!(http_error_text(401, "").starts_with("la clave no sirve"));
        assert!(http_error_text(429, "quota").contains("(429: quota)"));
        assert_eq!(gemini_model(&json!({ "gemini_model": "gemini-2.5-flash" })), GEMINI_DEFAULT);
    }

    #[test]
    fn los_modelos_apagados_pasan_al_que_los_reemplaza() {
        assert_eq!(openai_model(&json!({ "openai_model": "gpt-4.1-mini" })), OPENAI_DEFAULT);
        assert_eq!(openai_model(&json!({ "openai_model": "gpt-4.1-mini", "openai_base": "https://otro.test/v1" })), "gpt-4.1-mini");
        assert_eq!(openai_model(&json!({ "openai_model": "gpt-6.2-sol" })), "gpt-6.2-sol");
        let body = build_openai("s", &turns(), OPENAI_DEFAULT, 1.0, "").1;
        assert!(body.get("temperature").is_none() && body["reasoning_effort"] == "low");
    }

    #[test]
    fn calcula_lo_que_sale_un_pedido() {
        for list in [&GEMINI_MODELS[..], &OPENAI_MODELS[..]] {
            assert!(list.windows(2).all(|m| m[0].cost(1000, 200) <= m[1].cost(1000, 200)), "van del más barato al más caro");
        }
        let luna = OPENAI_MODELS[0];
        assert!((luna.cost(1_000_000, 0) - 0.2).abs() < 1e-9 && (luna.cost(100_000, 10_000) - 0.015).abs() < 1e-9);
        assert!(GEMINI_MODELS.iter().any(|m| m.id == GEMINI_DEFAULT) && OPENAI_MODELS.iter().any(|m| m.id == OPENAI_DEFAULT));
    }
}
