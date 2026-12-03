// Built-in UI plugins. Each registers itself through the same SDK that
// external plugins use (see sdk/index.ts and docs/PLUGINS.md).
import { registerPage } from "../sdk/registry";
import { Fly } from "./fly/Fly";
import { Plan } from "./plan/Plan";
import { Setup } from "./setup/Setup";
import { Params } from "./params/Params";
import { Tuning } from "./tuning/Tuning";
import { Inspector } from "./mavlink/Inspector";
import { Logs } from "./logs/Logs";
import { Review } from "./review/Review";
import { Plugins } from "./devtools/Plugins";
import { Simulator } from "./sim/Simulator";

registerPage({ id: "fly", title: "Fly", order: 10, component: Fly, plugin: "telemetry" });
registerPage({ id: "plan", title: "Plan", order: 20, component: Plan, plugin: "mission" });
registerPage({ id: "setup", title: "Setup", order: 30, component: Setup, plugin: "setup" });
registerPage({ id: "params", title: "Parameters", order: 40, component: Params, plugin: "params" });
registerPage({ id: "tuning", title: "Tuning", order: 50, component: Tuning, plugin: "params" });
registerPage({ id: "mavlink", title: "MAVLink", order: 60, component: Inspector, plugin: "telemetry" });
registerPage({ id: "logs", title: "Logs", order: 70, component: Logs, plugin: "logs" });
registerPage({ id: "review", title: "Review", order: 80, component: Review, plugin: "logs" });
registerPage({ id: "sim", title: "Simulator", order: 85, component: Simulator, plugin: "sim" });
registerPage({ id: "plugins", title: "Plugins", order: 900, component: Plugins, plugin: "host" });
