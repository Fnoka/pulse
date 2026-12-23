"""Voix de synthèse des essais. Prépare les questions de l'utilisateur en fichiers son, puis répond à la place
d'ElevenLabs : aucun crédit dépensé, aucune clé. Usage : voix.py <dossier des modèles> <port> <dossier des questions>"""
import json, re, sys, threading, time, wave
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import numpy as np
import sherpa_onnx as so

root, port, out = Path(sys.argv[1]), int(sys.argv[2]), Path(sys.argv[3])
d = root / "sherpa-onnx-supertonic-3-tts-int8-2026-05-11"
f = lambda n: str(d / n)
voice = so.OfflineTts(so.OfflineTtsConfig(model=so.OfflineTtsModelConfig(num_threads=2, supertonic=so.OfflineTtsSupertonicModelConfig(
    duration_predictor=f("duration_predictor.int8.onnx"), text_encoder=f("text_encoder.int8.onnx"), vector_estimator=f("vector_estimator.int8.onnx"),
    vocoder=f("vocoder.int8.onnx"), tts_json=f("tts.json"), unicode_indexer=f("unicode_indexer.bin"), voice_style=f("voice.bin")))))
lock = threading.Lock()

QUESTIONS = {
    "restaurants": "Combien j'ai dépensé en restaurants ce mois-ci ?",
    # « | » : une hésitation au milieu de la phrase.
    "hesite": "Combien j'ai dépensé | en transports ce mois-ci ?",
    "transports": "Et en transports ?",
    "resume": "Donne-moi l'actu de mes stats.",
    "papote": "Tu as vu le match hier soir ?",
    "supprime": "Supprime la dépense sushi.",
    "stop": "Attends, stop.",
    "merci": "Merci Jarvis.",
    "adieu": "Au revoir Jarvis.",
}


def say(text, who, rate):
    c = so.GenerationConfig()
    c.sid, c.num_steps, c.extra = who, 8, {"lang": "fr"}
    with lock:
        a = voice.generate(text, c)
    s = np.array(a.samples)
    s *= min(6.0, 0.09 / max(1e-4, float(np.sqrt((s**2).mean()))))
    n = int(len(s) * rate / a.sample_rate)
    s = np.interp(np.arange(n) * a.sample_rate / rate, np.arange(len(s)), s)
    return (np.clip(s, -0.98, 0.98) * 32767).astype("<i2")


out.mkdir(parents=True, exist_ok=True)
for name, text in QUESTIONS.items():
    with wave.open(str(out / f"{name}.wav"), "wb") as w:
        w.setnchannels(1), w.setsampwidth(2), w.setframerate(48000)
        parts = [say(p.strip(), 6, 48000) for p in text.split("|")]
        w.writeframes(np.concatenate([x for p in parts for x in (p, np.zeros(52800, "<i2"))][:-1]).tobytes())


class Service(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def do_GET(self):
        body = json.dumps({"voices": [], "voice_id": "essai", "name": "Essai"}).encode()
        self.send_response(200), self.send_header("Content-Length", str(len(body))), self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        r = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        text = re.sub(r"\[[^\]]*\]", " ", r["text"])
        t = time.time()
        pcm = say(text, 2, 24000).tobytes()
        print(f"{time.strftime('%H:%M:%S')} dit : {text.strip()} ({len(pcm) / 48000:.1f} s de voix, préparée en {time.time() - t:.1f} s)", flush=True)
        self.send_response(200), self.send_header("Transfer-Encoding", "chunked"), self.end_headers()
        try:
            # Des morceaux de taille impaire, comme un vrai réseau peut en livrer.
            for i in range(0, len(pcm), 9601):
                b = pcm[i : i + 9601]
                self.wfile.write(f"{len(b):x}\r\n".encode() + b + b"\r\n")
                time.sleep(0.03)
            self.wfile.write(b"0\r\n\r\n")
        except OSError:
            print("  interrompu", flush=True)


print("prêt", flush=True)
ThreadingHTTPServer(("127.0.0.1", port), Service).serve_forever()
