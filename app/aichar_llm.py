"""Pedidos a la IA de los Personajes IA: Gemini u OpenAI (lo elige el usuario).

Sin dependencias nuevas: urllib y JSON. `build_*` y `parse_*` no tocan la red (los usan los tests);
`complete()` hace el pedido y tarda, así que corre en un hilo (ver aichar.py).
"""
from __future__ import annotations

import json
import urllib.error
import urllib.request

PROVIDERS = (("gemini", "Gemini"), ("openai", "OpenAI"))
# Los que acepta Google AI Studio (los 2.x ya no se pueden usar con claves nuevas)
GEMINI_MODELS = ("gemini-3.8-flash", "gemini-3.5-flash-lite", "gemini-3.1-pro-preview")
OPENAI_MODELS = ("gpt-4.1-mini", "gpt-4.1", "gpt-4o-mini", "gpt-5-mini")
GEMINI_URL = "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
OPENAI_URL = "https://api.openai.com/v1"
TIMEOUT = 40
MAX_TOKENS = 400
GEMINI_MAX_TOKENS = 2048  # en Gemini el razonamiento también cuenta para el tope
REASONING_MAX_TOKENS = 2048  # los de OpenAI que razonan: el razonamiento también se cobra
# Lo que dice el personaje sale al aire: con la moderación prendida, Gemini corta lo dudoso y lo de
# OpenAI pasa por su API de moderación (gratis) antes de la voz
GEMINI_SAFETY = [{"category": c, "threshold": "BLOCK_LOW_AND_ABOVE"} for c in (
    "HARM_CATEGORY_HARASSMENT", "HARM_CATEGORY_HATE_SPEECH",
    "HARM_CATEGORY_SEXUALLY_EXPLICIT", "HARM_CATEGORY_DANGEROUS_CONTENT")]
MODERATION_MODEL = "omni-moderation-latest"


class LlmError(Exception):
    pass


def _openai_reasoning(model: str) -> bool:
    """Los modelos que razonan (o1, o3, o4, gpt-5…) no aceptan temperature ni un tope chico de tokens."""
    m = (model or "").lower().split("/")[-1]
    return m.startswith(("o1", "o3", "o4", "gpt-5"))


def build_gemini(system: str, messages: list[dict], model: str, temperature: float,
                 moderate: bool = True) -> tuple[str, dict]:
    """(url, cuerpo) de generateContent. messages: [{"role": "user"|"assistant", "text"}]."""
    contents = [{"role": "model" if m["role"] == "assistant" else "user", "parts": [{"text": m["text"]}]}
                for m in messages]
    config = {"temperature": float(temperature), "maxOutputTokens": GEMINI_MAX_TOKENS}
    if model.startswith("gemini-3"):
        # Que piense poco: contesta antes (Gemini 3 piensa a fondo si no se le dice; "minimal" no lo
        # aceptan todos los modelos)
        config["thinkingConfig"] = {"thinkingLevel": "low"}
    body = {"systemInstruction": {"parts": [{"text": system}]}, "contents": contents,
            "generationConfig": config}
    if moderate:
        body["safetySettings"] = GEMINI_SAFETY
    return GEMINI_URL.format(model=model), body


def gemini_model(cfg: dict) -> str:
    """El modelo elegido, o el primero de la lista si quedó uno viejo (2.x) de una versión anterior."""
    model = (cfg.get("gemini_model") or "").strip()
    if not model or model.startswith(("gemini-1", "gemini-2")):
        return GEMINI_MODELS[0]
    return model


def parse_gemini(data: dict) -> str:
    if data.get("error"):
        raise LlmError(data["error"].get("message") or "error de Gemini")
    cands = data.get("candidates") or []
    if not cands:
        reason = (data.get("promptFeedback") or {}).get("blockReason")
        raise LlmError(f"Gemini bloqueó el mensaje ({reason})" if reason else "Gemini no respondió nada")
    if cands[0].get("finishReason") in ("SAFETY", "PROHIBITED_CONTENT", "BLOCKLIST", "SPII"):
        raise LlmError("la moderación de Gemini bloqueó la respuesta: no se dijo nada")
    parts = (cands[0].get("content") or {}).get("parts") or []
    text = "".join(p.get("text", "") for p in parts if not p.get("thought")).strip()
    if not text:
        raise LlmError(f"Gemini respondió vacío ({cands[0].get('finishReason', 'sin motivo')})")
    return text


def build_openai(system: str, messages: list[dict], model: str, temperature: float,
                 base: str = OPENAI_URL) -> tuple[str, dict]:
    msgs = [{"role": "system", "content": system}]
    msgs += [{"role": m["role"], "content": m["text"]} for m in messages]
    body = {"model": model, "messages": msgs}
    if _openai_reasoning(model):
        body["max_completion_tokens"] = REASONING_MAX_TOKENS
    else:
        body["temperature"] = float(temperature)
        body["max_completion_tokens"] = MAX_TOKENS
    return (base or OPENAI_URL).rstrip("/") + "/chat/completions", body


def build_moderation(text: str, base: str = OPENAI_URL) -> tuple[str, dict]:
    return (base or OPENAI_URL).rstrip("/") + "/moderations", {"model": MODERATION_MODEL, "input": text}


def parse_moderation(data: dict) -> bool:
    """True si la moderación de OpenAI marcó el texto."""
    if data.get("error"):
        err = data["error"]
        raise LlmError(err.get("message") if isinstance(err, dict) else str(err))
    return any(r.get("flagged") for r in data.get("results") or [])


def parse_openai(data: dict) -> str:
    if data.get("error"):
        err = data["error"]
        raise LlmError(err.get("message") if isinstance(err, dict) else str(err))
    choices = data.get("choices") or []
    if not choices:
        raise LlmError("OpenAI no respondió nada")
    text = ((choices[0].get("message") or {}).get("content") or "").strip()
    if not text:
        raise LlmError(f"OpenAI respondió vacío ({choices[0].get('finish_reason', 'sin motivo')})")
    return text


def http_error_text(code: int, detail: str = "") -> str:
    """El error HTTP de la IA en palabras del streamer, con el detalle original corto entre paréntesis."""
    low = (detail or "").lower()
    if code in (401, 403) or "api key" in low or "api_key" in low:
        text = "la clave no sirve: revisala en IA y chat"
    elif code == 404 or "model" in low and ("not found" in low or "does not exist" in low):
        text = "ese modelo no existe o tu clave no lo puede usar: elegí otro en IA y chat"
    elif code == 429:
        text = "se acabó la cuota o hubo demasiados pedidos seguidos: esperá un rato o revisá tu plan"
    elif code >= 500:
        text = "el servicio de la IA está con problemas: probá en unos minutos"
    else:
        text = f"la IA rechazó el pedido (error {code})"
    detail = " ".join(str(detail or "").split())
    if detail:
        text += f" ({code}: {detail[:120]}{'…' if len(detail) > 120 else ''})"
    return text


def _post(url: str, body: dict, headers: dict) -> dict:
    req = urllib.request.Request(url, data=json.dumps(body).encode("utf-8"), method="POST",
                                 headers={"Content-Type": "application/json", **headers})
    try:
        with urllib.request.urlopen(req, timeout=TIMEOUT) as resp:
            return json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as e:
        try:
            data = json.loads(e.read().decode("utf-8", "replace"))
        except (ValueError, OSError):
            raise LlmError(http_error_text(e.code)) from None
        if isinstance(data, list) and data:  # Gemini a veces devuelve [{"error": ...}]
            data = data[0]
        if isinstance(data, dict) and data.get("error"):
            err = data["error"]
            msg = err.get("message") if isinstance(err, dict) else str(err)
            raise LlmError(http_error_text(e.code, msg)) from None
        raise LlmError(http_error_text(e.code)) from None
    except urllib.error.URLError as e:
        raise LlmError(f"sin conexión con la IA ({e.reason})") from None
    except TimeoutError:
        raise LlmError("la IA tardó demasiado en responder") from None


def complete(cfg: dict, system: str, messages: list[dict]) -> str:
    """Texto de la respuesta según los ajustes (sección "aichar"). Lanza LlmError."""
    provider = cfg.get("provider", "gemini")
    temperature = cfg.get("temperature", 1.0)
    if provider == "openai":
        key = (cfg.get("openai_key") or "").strip()
        if not key:
            raise LlmError("falta la clave de OpenAI (IA y chat)")
        base = cfg.get("openai_base") or OPENAI_URL
        auth = {"Authorization": f"Bearer {key}"}
        url, body = build_openai(system, messages, cfg.get("openai_model") or OPENAI_MODELS[0], temperature, base)
        text = parse_openai(_post(url, body, auth))
        if cfg.get("moderation", True):
            # Si la moderación no anda (o un servicio compatible no la tiene), no se dice nada: falla cerrado
            url, body = build_moderation(text, base)
            try:
                flagged = parse_moderation(_post(url, body, auth))
            except LlmError as e:
                raise LlmError(f"no se pudo moderar la respuesta ({e}): no se dijo nada") from None
            if flagged:
                raise LlmError("la moderación de OpenAI bloqueó la respuesta: no se dijo nada")
        return text
    key = (cfg.get("gemini_key") or "").strip()
    if not key:
        raise LlmError("falta la clave de Gemini (IA y chat)")
    url, body = build_gemini(system, messages, gemini_model(cfg), temperature, cfg.get("moderation", True))
    return parse_gemini(_post(url, body, {"x-goog-api-key": key}))
