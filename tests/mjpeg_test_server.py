#!/usr/bin/env python3
"""Serves ffmpeg's test pattern as MJPEG at http://127.0.0.1:8090/stream.mjpg (for UI tests)."""
import http.server, subprocess, threading

frames = {"jpg": b""}
def produce():
    p = subprocess.Popen(["ffmpeg", "-loglevel", "error", "-re", "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=15",
                          "-f", "image2pipe", "-c:v", "mjpeg", "-q:v", "5", "-"], stdout=subprocess.PIPE)
    buf = b""
    while True:
        buf += p.stdout.read(4096)
        s = buf.find(b"\xff\xd8"); e = buf.find(b"\xff\xd9", s + 2)
        if s >= 0 and e > s:
            frames["jpg"] = buf[s:e + 2]; buf = buf[e + 2:]
threading.Thread(target=produce, daemon=True).start()

class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "multipart/x-mixed-replace; boundary=frame")
        self.end_headers()
        import time
        try:
            while True:
                j = frames["jpg"]
                if j:
                    self.wfile.write(b"--frame\r\nContent-Type: image/jpeg\r\nContent-Length: %d\r\n\r\n" % len(j) + j + b"\r\n")
                time.sleep(1 / 15)
        except (BrokenPipeError, ConnectionResetError):
            pass
    def log_message(self, *a): pass
http.server.ThreadingHTTPServer(("127.0.0.1", 8090), H).serve_forever()
