import os
import unittest
from unittest.mock import MagicMock, patch

os.environ["QT_QPA_PLATFORM"] = "offscreen"

from PySide6.QtCore import QCoreApplication
app = QCoreApplication.instance() or QCoreApplication([])

from hub_settings import DEFAULTS, load_settings
from tts import TtsEngine, is_mod, is_vip, is_sub, is_privileged, has_permission


class TestTtsLogic(unittest.TestCase):
    def setUp(self):
        import copy
        self.settings = copy.deepcopy(DEFAULTS["tts"])
        self.settings["enabled"] = True
        self.settings["default_voice"] = "Microsoft Helena Desktop - Spanish (Spain)"
        self.settings["voices"] = {
            "Microsoft Helena Desktop - Spanish (Spain)": {
                "enabled": True, "command": "!helena", "volume": 100, "rate": 0
            },
            "Microsoft Sabina Desktop - Spanish (Mexico)": {
                "enabled": True, "command": "!sabina", "volume": 100, "rate": 0
            },
            "Microsoft Zira Desktop - English (United States)": {
                "enabled": False, "command": "!zira", "volume": 100, "rate": 0
            }
        }
        self.engine = TtsEngine(self.settings)
        # Mockear voces descubiertas
        self.engine.voices = {
            "Microsoft Helena Desktop - Spanish (Spain)": "64",
            "Microsoft Sabina Desktop - Spanish (Mexico)": "64",
            "Microsoft Zira Desktop - English (United States)": "64"
        }
        # Mockear _pump para evitar invocar PowerShell
        self.engine._pump = MagicMock()
        self.logs = []
        self.engine.log.connect(self.logs.append)

    # 1. ROLES Y PERMISOS + COMPATIBILIDAD
    def test_permission_roles(self):
        # 1.1 "all": todos permitidos
        self.settings["permission"] = "all"
        msg_user = {"platform": "kick", "username": "pepe", "message": "!tts hola", "badges": []}
        self.engine.handle_chat(msg_user)
        self.assertEqual(len(self.engine.queue), 1)
        self.assertEqual(self.engine.queue[0]["user"], "pepe")

        # 1.2 "subs": solo subs, vips y mods
        self.settings["permission"] = "subs"
        self.engine.queue.clear()
        self.engine._last_use.clear()

        # Usuario normal -> rechazado
        msg_normal = {"platform": "twitch", "username": "viewer", "message": "!tts hola", "badges": []}
        self.engine.handle_chat(msg_normal)
        self.assertEqual(len(self.engine.queue), 0)
        self.assertTrue(any("no tiene permiso" in l for l in self.logs))

        # Sub en Twitch -> aceptado
        msg_sub_tw = {"platform": "twitch", "username": "sub_tw", "message": "!tts hola", "badges": [{"type": "subscriber_twitch"}]}
        self.engine.handle_chat(msg_sub_tw)
        self.assertEqual(len(self.engine.queue), 1)

        # VIP en Twitch -> aceptado
        msg_vip_tw = {"platform": "twitch", "username": "vip_tw", "message": "!tts hola", "badges": [{"type": "vip_twitch"}]}
        self.engine.handle_chat(msg_vip_tw)
        self.assertEqual(len(self.engine.queue), 2)

        # Sub en Kick -> aceptado
        msg_sub_kick = {"platform": "kick", "username": "sub_kick", "message": "!tts hola", "badges": [{"badge_type": "subscriber"}]}
        self.engine.handle_chat(msg_sub_kick)
        self.assertEqual(len(self.engine.queue), 3)

        # Mod en YouTube -> aceptado
        msg_mod_yt = {"platform": "youtube", "username": "mod_yt", "message": "!tts hola", "badges": [{"type": "moderator_youtube"}]}
        self.engine.handle_chat(msg_mod_yt)
        self.assertEqual(len(self.engine.queue), 4)

        # Sub en TikTok -> aceptado
        msg_sub_tt = {"platform": "tiktok", "username": "sub_tt", "message": "!tts hola", "badges": [{"type": "subscriber_tiktok"}]}
        self.engine.handle_chat(msg_sub_tt)
        self.assertEqual(len(self.engine.queue), 5)

        # 1.3 "mods": solo mods y broadcaster
        self.settings["permission"] = "mods"
        self.engine.queue.clear()
        self.engine._last_use.clear()

        # Sub -> rechazado
        self.engine.handle_chat(msg_sub_tw)
        self.assertEqual(len(self.engine.queue), 0)

        # Mod -> aceptado
        self.engine.handle_chat(msg_mod_yt)
        self.assertEqual(len(self.engine.queue), 1)

        # Broadcaster Twitch -> aceptado
        msg_broadcaster = {"platform": "twitch", "username": "streamer", "message": "!tts hola", "badges": [{"type": "broadcaster_twitch"}]}
        self.engine.handle_chat(msg_broadcaster)
        self.assertEqual(len(self.engine.queue), 2)

        # 1.4 Compatibilidad con valores antiguos ("all", "mods")
        self.assertTrue(has_permission("all", []))
        self.assertFalse(has_permission("mods", []))
        self.assertTrue(has_permission("mods", [{"type": "moderator"}]))

    # 2. PRIVILEGIADOS SALTEAN COOLDOWN
    def test_privileged_skip_cooldown(self):
        self.settings["cooldown"] = 30
        self.settings["permission"] = "all"

        # Usuario normal manda dos mensajes seguidos
        msg1 = {"platform": "kick", "username": "viewer", "message": "!tts primero", "badges": []}
        msg2 = {"platform": "kick", "username": "viewer", "message": "!tts segundo", "badges": []}
        self.engine.handle_chat(msg1)
        self.assertEqual(len(self.engine.queue), 1)
        self.engine.handle_chat(msg2)
        # El segundo se descarta por cooldown
        self.assertEqual(len(self.engine.queue), 1)
        self.assertTrue(any("en cooldown" in l for l in self.logs))

        # Mod manda dos mensajes seguidos -> saltea cooldown
        mod_msg1 = {"platform": "kick", "username": "el_mod", "message": "!tts primero", "badges": [{"type": "moderator"}]}
        mod_msg2 = {"platform": "kick", "username": "el_mod", "message": "!tts segundo", "badges": [{"type": "moderator"}]}
        self.engine.handle_chat(mod_msg1)
        self.assertEqual(len(self.engine.queue), 2)
        self.engine.handle_chat(mod_msg2)
        self.assertEqual(len(self.engine.queue), 3)

    # 3. LISTA NEGRA DE USUARIOS (BLOCKED_USERS)
    def test_blocked_users(self):
        self.settings["blocked_users"] = ["spammer", "TrollUser"]
        self.settings["permission"] = "all"

        # Chat normal bloqueado (case-insensitive)
        msg1 = {"platform": "twitch", "username": "SpAmMeR", "message": "!tts spam spam", "badges": []}
        self.engine.handle_chat(msg1)
        self.assertEqual(len(self.engine.queue), 0)
        self.assertTrue(any("usuario bloqueado" in l for l in self.logs))

        msg2 = {"platform": "kick", "username": "trolluser", "message": "!tts troll", "badges": []}
        self.engine.handle_chat(msg2)
        self.assertEqual(len(self.engine.queue), 0)

        # Canje de Kick de usuario bloqueado
        self.settings["kick_reward"] = "voz de loquendo"
        reward_msg = {
            "type": "reward", "platform": "kick", "username": "Spammer",
            "rewardTitle": "voz de loquendo", "userInput": "texto canje"
        }
        self.engine.handle_chat(reward_msg)
        self.assertEqual(len(self.engine.queue), 0)

        # Usuario no bloqueado -> permitido
        msg_ok = {"platform": "twitch", "username": "amigo", "message": "!tts hola", "badges": []}
        self.engine.handle_chat(msg_ok)
        self.assertEqual(len(self.engine.queue), 1)

    # 4. VOZ PERSONAL (!voz)
    def test_user_voices(self):
        settings_saved = []
        self.engine.settings_updated.connect(lambda: settings_saved.append(True))

        # 4.1 "!voz" sin args lista las voces disponibles
        msg_list = {"platform": "twitch", "username": "user1", "message": "!voz", "badges": []}
        self.engine.handle_chat(msg_list)
        self.assertEqual(len(self.engine.queue), 0)
        self.assertTrue(any("voces disponibles" in l for l in self.logs))

        # 4.2 "!voz sabina" fija la voz de Sabina
        msg_set = {"platform": "twitch", "username": "user1", "message": "!voz sabina", "badges": []}
        self.engine.handle_chat(msg_set)
        self.assertEqual(self.settings["user_voices"].get("twitch:user1"), "Microsoft Sabina Desktop - Spanish (Mexico)")
        self.assertTrue(len(settings_saved) > 0)
        self.assertTrue(any("fijó su voz preferida" in l for l in self.logs))

        # 4.3 Cuando user1 dice !tts hola, usa Sabina en lugar de Helena
        msg_chat_user1 = {"platform": "twitch", "username": "user1", "message": "!tts hola sabina", "badges": []}
        self.engine.handle_chat(msg_chat_user1)
        self.assertEqual(len(self.engine.queue), 1)
        self.assertEqual(self.engine.queue[0]["voice"], "Microsoft Sabina Desktop - Spanish (Mexico)")

        # 4.4 Otro usuario usa la default (Helena)
        msg_chat_user2 = {"platform": "twitch", "username": "user2", "message": "!tts hola default", "badges": []}
        self.engine.handle_chat(msg_chat_user2)
        self.assertEqual(len(self.engine.queue), 2)
        self.assertEqual(self.engine.queue[1]["voice"], "Microsoft Helena Desktop - Spanish (Spain)")

        # 4.5 Voz por número (!voz 1)
        msg_set_num = {"platform": "kick", "username": "user3", "message": "!voz 1", "badges": []}
        self.engine.handle_chat(msg_set_num)
        self.assertIn("kick:user3", self.settings["user_voices"])

        # 4.6 Voz inexistente o deshabilitada -> rechazada con aviso
        msg_disabled = {"platform": "twitch", "username": "user4", "message": "!voz zira", "badges": []}
        self.engine.handle_chat(msg_disabled)
        self.assertNotIn("twitch:user4", self.settings["user_voices"])
        self.assertTrue(any("no encontrada o deshabilitada" in l for l in self.logs))

        # 4.7 "!voz reset" restablece
        msg_reset = {"platform": "twitch", "username": "user1", "message": "!voz reset", "badges": []}
        self.engine.handle_chat(msg_reset)
        self.assertNotIn("twitch:user1", self.settings["user_voices"])
        self.assertTrue(any("restableció su voz" in l for l in self.logs))

    # 5. COMANDOS DE MODERACIÓN POR CHAT
    def test_moderation_commands(self):
        self.settings["mod_prefix"] = "!tts"
        self.engine.skip = MagicMock()
        self.engine.clear = MagicMock()
        self.engine.set_paused = MagicMock()

        # 5.1 Usuario normal intenta !ttsskip -> denegado
        normal_skip = {"platform": "twitch", "username": "viewer", "message": "!ttsskip", "badges": []}
        self.engine.handle_chat(normal_skip)
        self.engine.skip.assert_not_called()
        self.assertTrue(any("sin permisos" in l for l in self.logs))

        # 5.2 Mod ejecuta !ttsskip
        mod_skip = {"platform": "twitch", "username": "mod1", "message": "!ttsskip", "badges": [{"type": "moderator_twitch"}]}
        self.engine.handle_chat(mod_skip)
        self.engine.skip.assert_called_once()
        self.assertTrue(any("omitió el mensaje" in l for l in self.logs))

        # 5.3 Mod ejecuta !ttsclear
        mod_clear = {"platform": "twitch", "username": "mod1", "message": "!ttsclear", "badges": [{"type": "moderator_twitch"}]}
        self.engine.handle_chat(mod_clear)
        self.engine.clear.assert_called_once()

        # 5.4 Mod ejecuta !ttspause y !ttsresume
        mod_pause = {"platform": "twitch", "username": "mod1", "message": "!ttspause", "badges": [{"type": "moderator_twitch"}]}
        self.engine.handle_chat(mod_pause)
        self.engine.set_paused.assert_called_with(True)

        mod_resume = {"platform": "twitch", "username": "mod1", "message": "!ttsresume", "badges": [{"type": "moderator_twitch"}]}
        self.engine.handle_chat(mod_resume)
        self.engine.set_paused.assert_called_with(False)

        # 5.5 Prefijo configurable
        self.settings["mod_prefix"] = "!bot"
        mod_custom = {"platform": "twitch", "username": "mod1", "message": "!botskip", "badges": [{"type": "moderator_twitch"}]}
        self.engine.handle_chat(mod_custom)
        self.assertEqual(self.engine.skip.call_count, 2)

    # 6. DICCIONARIO DE PRONUNCIACIÓN (REPLACEMENTS)
    def test_replacements(self):
        self.settings["replacements"] = {
            "xd": "jajá",
            "gg": "gé gé"
        }
        # Palabra completa minúscula
        clean, _ = self.engine.clean_text("hola xd que buena partida gg")
        self.assertEqual(clean, "hola jajá que buena partida gé gé")

        # Insensible a mayúsculas
        clean_upper, _ = self.engine.clean_text("XD partidazo GG")
        self.assertEqual(clean_upper, "jajá partidazo gé gé")

        # NO debe reemplazar dentro de otra palabra (ej: oxford)
        clean_word, _ = self.engine.clean_text("estudio en oxford")
        self.assertEqual(clean_word, "estudio en oxford")

    # 7. LÍMITE POR USUARIO EN COLA (MAX_PER_USER)
    def test_max_per_user(self):
        self.settings["max_per_user"] = 2
        self.settings["cooldown"] = 0

        # Encolar 2 mensajes del mismo usuario
        m1 = {"platform": "kick", "username": "pesado", "message": "!tts uno", "badges": []}
        m2 = {"platform": "kick", "username": "pesado", "message": "!tts dos", "badges": []}
        m3 = {"platform": "kick", "username": "pesado", "message": "!tts tres", "badges": []}

        self.engine.handle_chat(m1)
        self.engine.handle_chat(m2)
        self.assertEqual(len(self.engine.queue), 2)

        # El 3º se rechaza por límite por usuario
        self.engine.handle_chat(m3)
        self.assertEqual(len(self.engine.queue), 2)
        self.assertTrue(any("Límite de mensajes en cola" in l for l in self.logs))

        # Otro usuario sí puede encolar
        m_otro = {"platform": "kick", "username": "otro", "message": "!tts hola", "badges": []}
        self.engine.handle_chat(m_otro)
        self.assertEqual(len(self.engine.queue), 3)

    # 8. LEER ALERTAS (HANDLE_ALERT)
    def test_read_alerts(self):
        self.settings["read_alerts"] = True
        self.settings["alert_templates"] = {
            "sub": "{user} se suscribió a {platform}",
            "gift": "{user} regaló {amount} suscripciones en {platform}"
        }

        # 8.1 Alerta normal se encola
        alert_data = {
            "type": "sub",
            "platform": "twitch",
            "username": "SuperViewer",
            "amount": 1
        }
        self.engine.handle_alert(alert_data)
        self.assertEqual(len(self.engine.queue), 1)
        self.assertEqual(self.engine.queue[0]["text"], "SuperViewer se suscribió a Twitch")
        self.assertEqual(self.engine.queue[0]["source"], "alerta")

        # 8.2 Si read_alerts está en False, no se encola
        self.settings["read_alerts"] = False
        self.engine.handle_alert(alert_data)
        self.assertEqual(len(self.engine.queue), 1)

        # 8.3 Respeta banned_words en alertas
        self.settings["read_alerts"] = True
        self.settings["banned_words"] = ["prohibido"]
        bad_alert = {
            "type": "sub",
            "platform": "twitch",
            "username": "prohibido",
            "amount": 1
        }
        self.engine.handle_alert(bad_alert)
        self.assertEqual(len(self.engine.queue), 1)

        # 8.4 Respeta blocked_users en alertas
        self.settings["blocked_users"] = ["bloqueado"]
        blocked_alert = {
            "type": "sub",
            "platform": "twitch",
            "username": "bloqueado",
            "amount": 1
        }
        self.engine.handle_alert(blocked_alert)
        self.assertEqual(len(self.engine.queue), 1)


if __name__ == "__main__":
    unittest.main()
