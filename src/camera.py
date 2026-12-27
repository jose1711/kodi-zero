"""Send the camera to one Kodi while the app keeps standard input open.

One line of JSON comes first: address to listen on, Kodi's address, the
secret part of the path and whether to send sound. Prints "ready PORT",
"live AGE" with the milliseconds since time zero of the stream, and "gone", or
"error WORD". "late" says that Kodi stopped taking the stream. "silent" before
"ready" says that there is no microphone. Nothing is written to disk.
"""
import http.server
import json
import os
import socket
import sys
import threading
import time
from fractions import Fraction

SIZE = (1280, 720)
FPS = 25
# The sensor on CardputerZero runs its clock 1.2 times slower than libcamera
# thinks. Asked for 30 frames it gives 25.
ASKED_FPS = 30
BITRATE = 3_000_000
# Kodi opens the stream, closes it and opens it again.
GRACE = 5.0
UNCLAIMED = 30.0
# How long Kodi may take nothing, and how long the app then has to open it again.
STUCK = 4.0
RETRY = 60.0
RATE = 48000
# Kodi needs over a second to open the stream and stays that far behind. Under
# the path "quick" the stamps of the first moments are closer together, so
# Kodi plays those faster and catches up.
RUSH = 1.2
SKIPPED = 0.8


def rushed(seconds):
    if seconds < RUSH:
        return seconds * (RUSH - SKIPPED) / RUSH
    return seconds - SKIPPED


def say(*words):
    print(*words, flush=True)


def finish(*words):
    if words:
        say(*words)
    os._exit(0)


class Microphone:
    """Open for as long as the helper runs, and only when sound was asked for."""

    def __init__(self):
        self.lock = threading.Lock()
        self.sink = None
        self.works = False
        self.opened = threading.Event()
        threading.Thread(target=self.run, daemon=True).start()

    def ready(self):
        # With the microphone off in Gh0st OS this may never come.
        self.opened.wait(4)
        return self.works

    def run(self):
        try:
            import av

            # 20 ms at a time.
            options = {"sample_rate": str(RATE), "channels": "1", "fragment_size": "1920"}
            source = av.open("default", format="pulse", options=options)
            for frame in source.decode(audio=0):
                self.works = True
                self.opened.set()
                with self.lock:
                    if self.sink:
                        self.sink.hear(frame)
        except Exception as error:
            print(error, file=sys.stderr)
        finally:
            self.opened.set()

    def send_to(self, sink):
        with self.lock:
            self.sink = sink


def quick(PyavOutput):
    class Output(PyavOutput):
        def outputframe(self, frame, keyframe=True, timestamp=None, *args, **kwargs):
            timestamp = round(rushed(timestamp / 1e6) * 1e6)
            super().outputframe(frame, keyframe, timestamp, *args, **kwargs)

    return Output


def with_sound(PyavOutput, rush):
    class Output(PyavOutput):
        """Adds a sound track on the clock of the camera."""

        def __init__(self, *args, **kwargs):
            super().__init__(*args, **kwargs)
            self.muxing = threading.Lock()
            self.encoder = self.track = self.start_of_sound = None
            self.samples = 0

        def _add_stream(self, *args, **kwargs):
            super()._add_stream(*args, **kwargs)
            # Both tracks have to be there before the first frame.
            self.track = self._container.add_stream("aac", rate=RATE, layout="mono")
            self.track.bit_rate = 96_000
            # The default takes a quarter of a core here.
            self.track.codec_context.options = {"aac_coder": "fast"}

        def outputframe(self, *args, **kwargs):
            with self.muxing:
                super().outputframe(*args, **kwargs)

        def hear(self, frame):
            first = self.encoder and self.encoder.firsttimestamp
            if first is None or not self._container:
                return
            # PulseAudio stamps sound with the wall clock, libcamera the
            # picture with the time since boot.
            boot = time.time() - time.clock_gettime(time.CLOCK_BOOTTIME)
            heard = frame.time - boot - first / 1e6
            if self.start_of_sound is None:
                if heard < 0:
                    return
                self.start_of_sound = rushed(heard) if rush else heard
            hurry = rush and heard < RUSH
            if rush:
                heard = rushed(heard)
            # Two clocks drift apart. Follow slowly, the stamps are not even.
            error = heard - self.start_of_sound - self.samples / RATE
            if hurry:
                # Sound cannot be squeezed. Send less of it, and silent.
                if error < 0:
                    return
                for plane in frame.planes:
                    plane.update(bytes(plane.buffer_size))
            self.start_of_sound += error / 200
            frame.pts = self.samples
            frame.time_base = Fraction(1, RATE)
            self.samples += frame.samples
            for packet in self.track.encode(frame):
                late = round(self.start_of_sound / packet.time_base)
                packet.pts += late
                packet.dts += late
                if packet.pts < 0:
                    continue
                with self.muxing:
                    if self._container:
                        self._container.mux(packet)

    return Output


class Camera:
    def __init__(self, sound):
        self.microphone = Microphone() if sound else None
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
        except Exception as error:
            print(error, file=sys.stderr)
            finish("error", "busy")
        try:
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
        except Exception as error:
            # Another kind of camera, or too little memory.
            print(error, file=sys.stderr)
            finish("error", "setup")
        try:
            self.device.start()
        except Exception as error:
            print(error, file=sys.stderr)
            finish("error", "busy")
        if self.microphone and not self.microphone.ready():
            self.microphone = None
            say("silent")

    def start(self, fd, rush):
        from picamera2.encoders import H264Encoder
        from picamera2.outputs import PyavOutput

        # Matroska has a header. Kodi would study MPEG-TS for 5 seconds and
        # stay that far behind.
        options = {"flush_packets": "1", "live": "1", "cluster_time_limit": "100"}
        if self.microphone:
            PyavOutput = with_sound(PyavOutput, rush)
            # A microphone that falls silent must not hold the picture back.
            options["max_interleave_delta"] = "300000"
        if rush:
            PyavOutput = quick(PyavOutput)
        output = PyavOutput(f"pipe:{fd}", format="matroska", options=options)
        encoder = H264Encoder(bitrate=BITRATE, repeat=True, iperiod=FPS, framerate=FPS)
        self.device.start_encoder(encoder, output)
        if self.microphone:
            output.encoder = encoder
            self.microphone.send_to(output)

    def stop(self):
        if self.microphone:
            self.microphone.send_to(None)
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
    timeout = STUCK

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
        # Under a second of video. Whatever waits here is late already.
        self.connection.setsockopt(socket.SOL_SOCKET, socket.SO_SNDBUF, 131072)
        reader, writer = os.pipe()
        grace = GRACE
        try:
            rush = self.path.split("/")[2] == "quick"
            server.camera.start(writer, rush)
            started = time.monotonic()
            told = False
            while data := os.read(reader, 65536):
                self.wfile.write(data)
                if not told and time.monotonic() - started > 1:
                    told = True
                    say("live", 1000 - round(SKIPPED * 1000) * rush)
        except TimeoutError:
            grace = RETRY
            say("late")
        except OSError:
            pass
        finally:
            # The encoder may be blocked on a full pipe.
            threading.Thread(target=drain, args=(reader,), daemon=True).start()
            server.camera.stop()
            os.close(writer)
            server.deadline = time.monotonic() + grace
            server.streaming.release()


def drain(fd):
    while os.read(fd, 65536):
        pass
    os.close(fd)


def main():
    setup = json.loads(sys.stdin.readline())
    camera = Camera(setup.get("sound", False))
    server = Server((setup["listen"], 0), setup["kodi"], setup["path"], camera)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    threading.Thread(target=server.watch, daemon=True).start()
    say("ready", server.server_address[1])
    # Closed by the app, or by the kernel when the app dies.
    sys.stdin.read()
    finish()


main()
