# Genera el sonido de alerta por defecto: dos notas tipo campana (Mi5 y La5), 0,7 s, mono 44,1 kHz 16 bits.
import math
import struct
import sys
import wave

RATE = 44100
DUR = 0.7
NOTAS = [(0.00, 659.25), (0.12, 880.00)]  # (inicio en s, frecuencia en Hz)

muestras = []
for i in range(int(RATE * DUR)):
    t = i / RATE
    v = 0.0
    for inicio, f in NOTAS:
        dt = t - inicio
        if dt < 0:
            continue
        ataque = min(1.0, dt / 0.005)
        caida = math.exp(-dt * 6.0)
        # Fundamental más dos armónicos suaves para que suene a campana
        tono = math.sin(2 * math.pi * f * dt) + 0.35 * math.sin(2 * math.pi * 2 * f * dt) * math.exp(-dt * 10) \
            + 0.15 * math.sin(2 * math.pi * 3.01 * f * dt) * math.exp(-dt * 14)
        v += ataque * caida * tono
    # Fundido final para que no haga clic
    fin = min(1.0, (DUR - t) / 0.05)
    muestras.append(v * fin)

pico = max(abs(m) for m in muestras)
escala = 0.8 * 32767 / pico
with wave.open(sys.argv[1], 'wb') as w:
    w.setnchannels(1)
    w.setsampwidth(2)
    w.setframerate(RATE)
    w.writeframes(b''.join(struct.pack('<h', int(m * escala)) for m in muestras))
print('ok', len(muestras) / RATE, 's')
