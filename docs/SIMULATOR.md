# Simulator: fly without a drone

ITA-DS can start simulated vehicles itself. Each one runs the **real ArduCopter firmware** (ArduPilot SITL) with **[rust-sitl](https://github.com/andrekuros/rust-sitl)'s vehicle physics**, so everything in ITA-DS works with it: Fly, Plan, Setup, Parameters, Tuning, Logs, plugins and the API. It runs on **Windows without WSL**, as well as Linux and macOS.

![The Simulator page with a vehicle running and its 3D view](img/simulator.png)

## Use it

1. Open the **Simulator** tab and click **Start vehicle**.
2. The vehicle appears in the vehicle list within seconds. Wait for GPS lock (about 30 s; watch the messages on **Fly**).
3. On **Fly**: mode **GUIDED**, **Arm**, **Takeoff**. Or plan a mission and fly it in AUTO.

![A simulated quad holding 5 m in GUIDED over the ITA campus](img/fly-simulated.png)

| Option | Choices |
|---|---|
| Vehicle | **Quadcopter** (ArduPilot's default 3 kg 4S quad) or **Indoor 18650** (2S quad with pack sag and ground effect) |
| GPS | indoor only: off = optical flow + downward rangefinder (LOITER above 1 m) |
| Home | ITA (São José dos Campos), ArduPilot's test field, or any `lat,lon,alt,heading` |
| Speed | 1× (real time), 2×, 5×, 10× |

Start several vehicles for swarm or multi-vehicle work: each gets its own system id (1, 2, 3, …). **3D view** shows the physics' ground truth beside ITA-DS's estimate. **Log** shows the firmware's console if a vehicle stops.

## Installing the simulator

The **Windows downloads of ITA-DS include it** (`simulator\` next to `itads.exe`, or in the installer). Nothing else to install.

Otherwise, unzip rust-sitl's `rust-sitl-windows-x64.zip` into the `sim` folder of the ITA-DS data folder (`C:\Users\<you>\itads-data\sim\`). The Simulator page says where it looked if it can't find it.

On Linux and macOS, point ITA-DS at a folder with the same layout. You can use links into your own ArduPilot and rust-sitl builds:

```text
<folder>/ardupilot/arducopter        build/sitl/bin/arducopter (with the rust-sitl patches, or stock)
<folder>/bin/json_hover              rust-sitl: cargo build --release --example json_hover
<folder>/params/                     ArduPilot's copter.parm + rust-sitl's params/*.parm
```

Then use `[plugin.sim] dir = "<folder>"` in `itads.toml`, or `ITADS_SIM_DIR=<folder>`, or put it in `~/itads-data/sim/`.

## How it works

The `sim` plugin (`plugins/sim`) starts two programs per vehicle and adds a link to it. Vehicle N uses SITL instance N:

| | Vehicle N |
|---|---|
| MAVLink (ITA-DS connects) | TCP 5760 + 10N |
| firmware ↔ physics | UDP 9002 + 10N |
| 3D view | http://127.0.0.1:8100+N |
| system id | N + 1 |
| working folder (eeprom, logs, console output) | `<data-dir>/sim/vehicleN` |

The simulator programs are stopped with their vehicle, and also when ITA-DS exits, even if it is killed (a Windows job object, or the Linux parent-death signal).

## From scripts and plugins

```bash
curl -X POST localhost:8080/api/v1/call/sim.start -H 'Content-Type: application/json' -d '{"model": "indoor", "gps": false}'
curl -X POST localhost:8080/api/v1/call/sim.status -H 'Content-Type: application/json' -d '{}'
curl -X POST localhost:8080/api/v1/call/sim.stop -H 'Content-Type: application/json' -d '{"instance": 0}'
```

Methods: `sim.status`, `sim.start`, `sim.stop`, `sim.stop_all`, `sim.log`; event `sim.vehicles`. See [API.md](API.md#sim--simulator). `tests/e2e_sim.py` starts two vehicles, flies both and lands them. CI runs it on Windows on every push.

## Teaching

- Each student runs ITA-DS on their own Windows PC, with no drone, WSL or toolchain needed.
- The same firmware and parameters as the real vehicle: what students tune in the simulator transfers.
- For repeatable experiments, batch runs and reinforcement learning, use rust-sitl directly (scenarios, Gymnasium environment): see its documentation.
