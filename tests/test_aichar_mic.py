"""Micrófono de Personajes IA: en «pulsar para hablar» se abre solo mientras grabás (N-07 de la auditoría v2).
Sin micrófono real: se reemplaza la apertura del dispositivo."""
import aichar_mic


class FakeSource:
    def __init__(self):
        self.stopped = False

    def stop(self):
        self.stopped = True

    def deleteLater(self):
        pass


def armed_listener(mode="push"):
    mic = aichar_mic.MicListener({"mode": mode})
    opened = []

    def fake_open():
        if mic.source is None:
            mic.source = FakeSource()
            opened.append(mic.source)
        return ""
    mic._open = fake_open
    mic._armed = True              # como si start() hubiera elegido el dispositivo
    mic._set_state("ready")
    return mic, opened


def test_push_to_talk_opens_only_while_recording():
    mic, opened = armed_listener()
    assert mic.source is None and mic.state == "ready"          # armado pero cerrado
    assert mic.push_start() is True
    assert mic.source is not None and mic.state == "recording"
    source = mic.source
    mic.push_stop()                                               # nada grabado: no transcribe
    assert mic.source is None and source.stopped and mic.state == "ready"
    assert len(opened) == 1


def test_push_does_nothing_when_not_armed_or_in_other_mode():
    mic, opened = armed_listener()
    mic.stop()
    assert mic.push_start() is False and opened == [] and mic.state == "off"
    mic, opened = armed_listener(mode="always")
    assert mic.push_start() is False


def test_stop_closes_and_disarms():
    mic, _ = armed_listener()
    mic.push_start()
    source = mic.source
    mic.stop()
    assert source.stopped and mic.source is None and not mic._armed and mic.state == "off"
