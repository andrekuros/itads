// Gamepad → MANUAL_CONTROL at 25 Hz (mode 2: left stick throttle/yaw, right stick roll/pitch).
import { signal } from "@preact/signals";
import { send, selected, toast } from "./api";

export const joystickOn = signal(false);
export const joystickInfo = signal<string>("");
let timer: number | undefined;

const dz = (v: number) => (Math.abs(v) < 0.04 ? 0 : v);

export function setJoystick(on: boolean) {
  if (on) {
    const pads = navigator.getGamepads?.().filter(Boolean) ?? [];
    if (!pads.length) {
      toast("No gamepad found. Plug it in and press a button first.", "err");
      return;
    }
    joystickOn.value = true;
    joystickInfo.value = pads[0]!.id;
    timer = window.setInterval(() => {
      const p = navigator.getGamepads().filter(Boolean)[0];
      if (!p || selected.value == null) return;
      const a = p.axes;
      let buttons = 0;
      p.buttons.forEach((b, i) => {
        if (b.pressed && i < 16) buttons |= 1 << i;
      });
      send("flight.manual_control", {
        sysid: selected.value,
        x: Math.round(-dz(a[3] ?? 0) * 1000), // pitch (forward = +)
        y: Math.round(dz(a[2] ?? 0) * 1000), // roll
        z: Math.round(((1 - (a[1] ?? 0)) / 2) * 1000), // throttle 0..1000
        r: Math.round(dz(a[0] ?? 0) * 1000), // yaw
        buttons,
      });
    }, 40);
  } else {
    joystickOn.value = false;
    clearInterval(timer);
  }
}
