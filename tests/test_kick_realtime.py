from clipper_sources import PUSHER_CLUSTER, PUSHER_KEY, parse_realtime, pusher_url


def test_clave_del_chat_desde_la_respuesta_de_kick():
    body = ('{"data":{"connections":[{"credentials":{"app_key":"abc123","cluster":"us3"},'
            '"provider":"pusher"}],"mode":"websocket"},"message":"success"}')
    assert parse_realtime(body) == ("abc123", "us3")
    assert pusher_url("abc123", "us3").startswith("wss://ws-us3.pusher.com/app/abc123?")


def test_respuesta_sin_pusher_usa_la_clave_conocida():
    centrifugo = '{"data":{"connections":[{"credentials":{"url":"wss://x"},"provider":"centrifugo"}]}}'
    assert parse_realtime(centrifugo) is None
    assert parse_realtime("no es json") is None
    assert parse_realtime('{"data":null}') is None
    assert f"/app/{PUSHER_KEY}?" in pusher_url() and f"ws-{PUSHER_CLUSTER}." in pusher_url()
