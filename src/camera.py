"""Send the camera to one Kodi while the app keeps standard input open.

One line of JSON comes first: address to listen on, Kodi's address and the
secret part of the path. Prints "ready PORT", "live" and "gone", or
"error WORD". Nothing is written to disk.
"""
import http.server
import json
import os
import sys
import threading
import time

NAME = "Zero camera.mkv"
SIZE = (1280, 720)
FPS = 25
# The sensor on CardputerZero runs its clock 1.2 times slower than libcamera
# thinks. Asked for 30 frames it gives 25.
ASKED_FPS = 30
BITRATE = 3_000_000
# Kodi opens the stream, closes it and opens it again.
GRACE = 5.0
UNCLAIMED = 30.0


def say(*words):
    print(*words, flush=True)


def finish(*words):
    if words:
        say(*words)
    os._exit(0)


class Camera:
    def __init__(self):
        os.environ["LIBCAMERA_LOG_LEVELS"] = "*:ERROR"
        # Fewer raw buffers, so that video fits into the contiguous memory.
        config = "/usr/share/gh0st-camera/vc4.yaml"
        if os.path.exists(config):
            os.environ.setdefault("LIBCAMERA_RPI_CONFIG_FILE", config)
        try:
            from libcamera import Transform
            from picamera2 import Picamera2
        except ImportError:
            finish("error", "software")
        try:
            found = Picamera2.global_camera_info()
        except RuntimeError:
            found = []
        if not found:
            finish("error", "missing")
        try:
            self.device = Picamera2()
            self.device.configure(
                self.device.create_video_configuration(
                    main={"size": SIZE, "format": "YUV420"},
                    raw={"size": (1640, 1232)},
                    controls={"FrameRate": ASKED_FPS},
                    buffer_count=5,
                    # The sensor sits upside down.
                    transform=Transform(hflip=1, vflip=1),
                )
            )
            self.device.start()
        except Exception as error:
            print(error, file=sys.stderr)
            finish("error", "busy")

    def start(self, fd):
        from picamera2.encoders import H264Encoder
        from picamera2.outputs import PyavOutput

        # Matroska has a header. Kodi would study MPEG-TS for 5 seconds and
        # stay that far behind.
        options = {"flush_packets": "1", "live": "1", "cluster_time_limit": "100"}
        output = PyavOutput(f"pipe:{fd}", format="matroska", options=options)
        encoder = H264Encoder(bitrate=BITRATE, repeat=True, iperiod=FPS, framerate=FPS)
        self.device.start_encoder(encoder, output)

    def stop(self):
        self.device.stop_encoder()


class Server(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, address, kodi, path, camera):
        self.kodi, self.path, self.camera = kodi, path, camera
        self.streaming = threading.Lock()
        self.deadline = time.monotonic() + UNCLAIMED
        super().__init__(address, Handler)

    def verify_request(self, _request, client_address):
        return client_address[0] == self.kodi

    def handle_error(self, *_):
        pass

    def watch(self):
        while True:
            time.sleep(0.5)
            if not self.streaming.locked() and time.monotonic() > self.deadline:
                finish("gone")


class Handler(http.server.BaseHTTPRequestHandler):
    timeout = 10

    def log_message(self, *_):
        pass

    def head(self):
        # Kodi also asks for the folder and for subtitles. Any delay here
        # would delay the picture for good.
        if self.path.partition("/")[2].partition("/")[0] != self.server.path or (
            not self.path.endswith(".mkv")
        ):
            self.send_error(404)
            return False
        self.send_response(200)
        self.send_header("Content-Type", "video/x-matroska")
        self.send_header("Accept-Ranges", "none")
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        return True

    def do_HEAD(self):
        self.head()

    def do_GET(self):
        server = self.server
        if not self.head() or not server.streaming.acquire(timeout=3):
            return
        reader, writer = os.pipe()
        try:
            server.camera.start(writer)
            started = time.monotonic()
            told = False
            while data := os.read(reader, 65536):
                self.wfile.write(data)
                if not told and time.monotonic() - started > 1:
                    told = True
                    say("live")
        except OSError:
            pass
        finally:
            # The encoder may be blocked on a full pipe.
            threading.Thread(target=drain, args=(reader,), daemon=True).start()
            server.camera.stop()
            os.close(writer)
            server.deadline = time.monotonic() + GRACE
            server.streaming.release()


def drain(fd):
    while os.read(fd, 65536):
        pass
    os.close(fd)


def main():
    setup = json.loads(sys.stdin.readline())
    camera = Camera()
    server = Server((setup["listen"], 0), setup["kodi"], setup["path"], camera)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    threading.Thread(target=server.watch, daemon=True).start()
    say("ready", server.server_address[1])
    # Closed by the app, or by the kernel when the app dies.
    sys.stdin.read()
    finish()


main()
