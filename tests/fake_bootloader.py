#!/usr/bin/env python3
"""Emulates a PX4/ArduPilot bootloader on a pseudo-terminal, for testing the
flasher without hardware. Prints the pty path, then serves until killed.

  python3 tests/fake_bootloader.py [--board-id 140] [--flash 1966080] [--out flashed.bin]
"""
import argparse, os, sys, tty, zlib

ap = argparse.ArgumentParser()
ap.add_argument("--board-id", type=int, default=140)
ap.add_argument("--flash", type=int, default=1966080)
ap.add_argument("--out", default="flashed.bin")
a = ap.parse_args()

master, slave = os.openpty()
tty.setraw(slave)
print(os.ttyname(slave), flush=True)
flash = bytearray(b"\xff" * a.flash)
ptr = 0
buf = b""

def rd(n):
    global buf
    while len(buf) < n:
        buf += os.read(master, 4096)
    out, buf = buf[:n], buf[n:]
    return out

def ok(): os.write(master, b"\x12\x10")

while True:
    c = rd(1)[0]
    if c == 0x21:            # GET_SYNC
        rd(1); ok()
    elif c == 0x22:          # GET_DEVICE
        p = rd(2)[0]
        v = {1: 5, 2: a.board_id, 3: 0, 4: a.flash}.get(p, 0)
        os.write(master, v.to_bytes(4, "little")); ok()
    elif c == 0x23:          # CHIP_ERASE
        rd(1); flash[:] = b"\xff" * a.flash; ptr = 0; ok()
    elif c == 0x27:          # PROG_MULTI
        n = rd(1)[0]; data = rd(n); rd(1)
        flash[ptr:ptr + n] = data; ptr += n; ok()
    elif c == 0x29:          # GET_CRC (zlib CRC over the whole flash, uploader convention)
        rd(1)
        crc = (zlib.crc32(bytes(flash), 0xFFFFFFFF) ^ 0xFFFFFFFF) & 0xFFFFFFFF
        os.write(master, crc.to_bytes(4, "little")); ok()
    elif c == 0x30:          # REBOOT
        rd(1); ok()
        open(a.out, "wb").write(bytes(flash[:ptr]))
        print(f"rebooted; {ptr} bytes programmed -> {a.out}", flush=True)
    else:
        pass                 # noise (e.g. MAVLink): ignored like a real bootloader
