"""Record short messages and hand each to one Kodi, while the app keeps
standard input open.

One line of JSON comes first: address to listen on, Kodi's address and the
secret part of the path. Then "rec" opens the microphone, "cancel" closes it
and "send NAME" closes it and serves the message under that name. Prints
"ready PORT", "on" when the microphone runs, "level N" from 0 to 100, "sent
MILLISECONDS", "short" for a message without speech, or "error WORD".
Nothing is written to disk.
"""
import array
import http.server
import io
import json
import math
import os
import re
import sys
import threading
import wave

RATE = 24000
BLOCK = RATE // 20
LONGEST = 31
# The key that ends the message clicks close to the microphone.
CLICK = 0.12
SHORTEST = 0.3
# The microphone of Zero pops at full volume when it opens, for 150 ms.
POP = 4
# A sound system needs a moment to wake up.
SILENCE = 0.35
LOUD = 7000
MOST = 24
# Below this there is only the noise of a quiet room.
NOTHING = 10


def say(*words):
    print(*words, flush=True)


def chime():
    out = array.array("h", bytes(2 * int(SILENCE * RATE)))
    for tone in (660, 880):
        n = int(0.16 * RATE)
        for i in range(n):
            fade = min(1, i / 200) * (1 - i / n)
            out.append(int(6000 * fade * math.sin(2 * math.pi * tone * i / RATE)))
    return out


def rms(block):
    middle = sum(block) / len(block)
    return math.sqrt(sum((v - middle) ** 2 for v in block) / len(block))


def volume(samples):
    blocks = [samples[i : i + BLOCK] for i in range(0, len(samples), BLOCK)]
    # One knock is no measure, a tenth of the message is.
    volumes = sorted(map(rms, blocks))
    return volumes[-1 - len(volumes) // 10]


def louder(samples):
    """Speech at an even volume, however far the mouth was."""
    gain = min(MOST, max(1, LOUD / max(volume(samples), 1)))
    middle = sum(samples) / len(samples)
    return array.array(
        "h", [max(-32767, min(32767, int((v - middle) * gain))) for v in samples]
    )


def packed(samples):
    out = io.BytesIO()
    with wave.open(out, "wb") as file:
        file.setnchannels(1)
        file.setsampwidth(2)
        file.setframerate(RATE)
        file.writeframes((chime() + louder(samples)).tobytes())
    return out.getvalue()


class Microphone:
    """Open only from "rec" to "send" or "cancel"."""

    def __init__(self):
        self.samples = array.array("h")
        self.open = True
        self.thread = threading.Thread(target=self.run, daemon=True)
        self.thread.start()

    def run(self):
        try:
            import av

            options = {"sample_rate": str(RATE), "channels": "1", "fragment_size": str(2 * BLOCK)}
            source = av.open("default", format="pulse", options=options)
            try:
                for n, frame in enumerate(source.decode(audio=0)):
                    if not self.open:
                        return
                    if n < POP:
                        continue
                    if not self.samples:
                        say("on")
                    block = array.array("h", bytes(frame.planes[0])[: 2 * frame.samples])
                    if len(self.samples) < LONGEST * RATE:
                        self.samples.extend(block)
                    decibels = 20 * math.log10(max(rms(block), 1) / 32768)
                    say("level", max(0, min(100, round((decibels + 66) * 2))))
            finally:
                source.close()
        except ImportError:
            say("error", "software")
        except Exception as error:
            print(error, file=sys.stderr)
            say("error", "microphone")

    def close(self):
        self.open = False
        self.thread.join(1)
        return self.samples[: -int(CLICK * RATE)]


class Server(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, address, kodi, path):
        self.kodi, self.path = kodi, path
        self.name, self.data = "", b""
        super().__init__(address, Handler)

    def verify_request(self, _request, client_address):
        return client_address[0] == self.kodi

    def handle_error(self, *_):
        pass


class Handler(http.server.BaseHTTPRequestHandler):
    timeout = 10

    def log_message(self, *_):
        pass

    def do_HEAD(self):
        self.answer(False)

    def do_GET(self):
        self.answer(True)

    def answer(self, body):
        data, name = self.server.data, self.server.name
        if not data or self.path != f"/{self.server.path}/{name}":
            return self.send_error(404)
        first, last = 0, len(data) - 1
        wanted = re.fullmatch(r"bytes=(\d+)-(\d*)", self.headers.get("Range", ""))
        if wanted:
            first = int(wanted[1])
            last = min(last, int(wanted[2] or last))
            if first > last:
                return self.send_error(416)
        self.send_response(206 if wanted else 200)
        if wanted:
            self.send_header("Content-Range", f"bytes {first}-{last}/{len(data)}")
        # Kodi keeps one queue for music and one for video. The name decides
        # which of them the message replaces.
        video = name.endswith(".mkv")
        self.send_header("Content-Type", "video/x-matroska" if video else "audio/wav")
        self.send_header("Content-Length", str(last - first + 1))
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        if body:
            self.wfile.write(data[first : last + 1])


def main():
    setup = json.loads(sys.stdin.readline())
    server = Server((setup["listen"], 0), setup["kodi"], setup["path"])
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        # It takes over a second here, and then "rec" does not have to wait.
        import av  # noqa: F401
    except ImportError:
        say("error", "software")
        os._exit(0)
    say("ready", server.server_address[1])
    microphone = None
    # Closed by the app, or by the kernel when the app dies.
    for line in sys.stdin:
        word, _, name = line.strip().partition(" ")
        samples = microphone.close() if microphone else array.array("h")
        microphone = None
        if word == "rec":
            server.data = b""
            microphone = Microphone()
        elif word == "send":
            if len(samples) < SHORTEST * RATE or volume(samples) < NOTHING:
                say("short")
                continue
            data = packed(samples)
            server.name, server.data = name, data
            say("sent", len(data) * 500 // RATE)
    os._exit(0)


main()
