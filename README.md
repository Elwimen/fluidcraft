<p align="center">
  <img src="assets/icon/fluidcraft-256.png" width="96" height="96" alt="FluidCraft" />
</p>

<h1 align="center">FluidCraft</h1>

<p align="center">
  <strong>An open-source pneumatic, hydraulic and electro-pneumatic circuit simulator built in pure Rust.</strong><br />
  Draw a circuit from ISO 1219 symbols, press Start, and operate it: pistons move, lines light up
  with pressure, relays click and the state diagram records it all. Run it on your desktop, in your
  browser, or let AI agents build and test circuits through the built-in MCP server.
</p>

<div align="center">

[![Download for Linux][badge-linux]][linux-appimage]
[![Run it in your browser][badge-web]](#in-the-browser)

</div>

<p align="center">
  <img alt="Pure Rust" src="https://img.shields.io/badge/pure-Rust-2a7be0?style=flat-square&logo=rust&logoColor=white">
  <img alt="Linux and Web" src="https://img.shields.io/badge/Linux%20%C2%B7%20Web-123f7d?style=flat-square">
  <img alt="MCP server included" src="https://img.shields.io/badge/MCP-ready-123f7d?style=flat-square">
  <img alt="License: MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-123f7d?style=flat-square">
  <a href="ROADMAP.md"><img alt="Status: young and moving fast" src="https://img.shields.io/badge/status-young%20%26%20moving%20fast-2a7be0?style=flat-square"></a>
</p>

<p align="center">
  <a href="#download">Download</a> ·
  <a href="#what-works">What works</a> ·
  <a href="#use">Use</a> ·
  <a href="#printing">Printing</a> ·
  <a href="#ai-agents-mcp">AI agents</a> ·
  <a href="#build-from-source">Build</a> ·
  <a href="#how-the-simulation-works">How it works</a> ·
  <a href="ROADMAP.md">Roadmap</a>
</p>

![FluidCraft: a hydraulic counterbalance circuit (power unit, 4/3 valve, counterbalance valve, cylinder and load gauge) on the sheet, with the ribbon above and the properties panel on the right](docs/screenshots/counterbalance.png)

## Download

- **Linux:** the [AppImage][linux-appimage]. Make it executable and run it:
  `chmod +x FluidCraft-*-x86_64.AppImage && ./FluidCraft-*-x86_64.AppImage`.
  Built on Ubuntu 22.04, so it runs on distributions with glibc 2.35 or newer.
- **Web:** build it once with [Trunk](#in-the-browser) and host `dist/web/` anywhere.
- **Windows and macOS:** build from source for now (below).

## What works

- **Pneumatics:** configurable directional valves (2/2 … 5/3, any actuators, detent, exhaust
  fittings), cylinders with marks, end cushions, external force, through rod, rodless and
  two-piston (tandem) variants, a rodless drive with a mounted valve, semi-rotary actuator,
  air motor, fluidic muscle; pressure, flow and logic valves (3-fold OR / AND groups too);
  time delay, quick exhaust, stepper modules, a step sequencer, counters, two-hand block;
  vacuum (ejector, suction cup, vacuum switch); air preparation, reservoirs and long tubes.
- **Hydraulics:** power unit, fixed, variable and pressure-compensated pumps, 4/3 valves
  with all the usual centres, relief (also pilot-operated with vent), reducing, sequence and
  counterbalance valves, flow control, accumulator, motor. **Air and oil mix** in one circuit,
  joined by an air-oil tank or a pressure intensifier; each network finds its medium itself.
- **24 V control:** rails, pushbuttons, latching switches, limit switches, proximity sensors
  (reed, inductive, capacitive, optical), pressure switches, relays, timer relays, counters,
  solenoids and lamps. Current paths are numbered and contact tables drawn under the coils.
- **Analog control:** setpoints, analog pressure / position / flow sensors, a PID controller
  and a comparator; proportional valves and regulators follow their 0–10 V input. Example:
  closed-loop position control.
- **Simulation:** ISO 6358 flow, compressible air and stiff oil, piston mass and friction,
  live settings while it runs, pause, step, valves switched by hand while paused, and a
  state diagram of everything with CSV export.
- **Editing:** undo for everything, copy and paste between windows, lines routed around the
  symbols (least-cost router) that stretch when you move a part, a searchable library that
  docks at the side or top or floats, graphical property editors, light and dark themes.
- **Printing:** print preview, print to a printer or save as PDF (below).
- **Desktop app, browser app, command line and MCP server**, all running the same commands.

Status and plans: [ROADMAP.md](ROADMAP.md). Examples: File ▸ Examples (*Component overview*
shows the whole library).

## Use

- Pick a component in the **Library** (or search it) and click the sheet to place it
  (Shift keeps placing).
- Drag from one port to another to lay a line; it is routed around the symbols. A red ring
  marks a port with no line: in the simulation it is open to atmosphere (or drains to tank).
- Drag a component or junction to move it; its lines stretch along. **Arrange ▸ Tidy lines**
  re-routes the selection, or the whole sheet. Drag a line segment to shape it by hand.
- **R** or double-click rotates, **Del** deletes, **Ctrl+Z / Ctrl+Y** undo and redo, scroll
  zooms, the middle or right button pans; **Ctrl+C / X / V / D** copy, cut, paste, duplicate.
- **F5** starts and stops the simulation, **Space** pauses. Click and hold a pushbutton
  valve, click a lever valve to toggle it. Select a component while it runs to change its
  live settings.
- The **state diagram** under the sheet plots every state over time; drag a row's lower
  edge to make it taller.

## Printing

File ▸ Print… (Ctrl+P) opens a print preview: the schematic with a title block, the state
diagram of the last run, a parts list with every setting, and the connections, on A4 or A3.
**Print** sends it to a printer (on Linux and macOS through the system print service) and
**Save as PDF** writes a PDF set in the interface's own typeface, with searchable text.

## AI agents (MCP)

`fluidcraft-cli mcp` is a [Model Context Protocol](https://modelcontextprotocol.io) server.
Headless it works on its own circuit; with View ▸ *Allow agent control* on in the app (or
`fluidcraft --allow-agents`), its `attach_window` tool drives the open window so you can watch.

```sh
claude mcp add fluidcraft -- fluidcraft-cli mcp
# from the AppImage:
claude mcp add fluidcraft -- env FLUIDCRAFT_APPIMAGE_CLI=1 /path/to/FluidCraft-x86_64.AppImage mcp
```

The desktop app also has an **Assistant** panel (Ctrl+Shift+A) that talks to a coding agent
you already use (Claude Code, OpenCode, Codex, Gemini CLI over ACP) or to a model endpoint
(OpenAI- or Anthropic-compatible); it edits the circuit with the same tools, one undo step per
message. The command line also runs circuits on its own:
`fluidcraft-cli run my.fluidcraft.json --seconds 5 --press S1@0.5 --csv out.csv`.

## Build from source

```sh
cargo run --release -p fluidcraft                         # desktop app
cargo run --release -p fluidcraft -- my.fluidcraft.json
cargo run --release -p fluidcraft-cli -- examples          # the built-in examples
```

Linux needs the usual windowing packages (Wayland or X11, xkbcommon) and the D-Bus and OpenSSL
development files. Checks before a commit are listed in [AGENTS.md](AGENTS.md).

**AppImage:** `packaging/linux/build-compat.sh` builds the release in an Ubuntu 22.04
container (Docker or Podman), then `packaging/linux/appimage.sh --compat` packs
`dist/FluidCraft-<version>-x86_64.AppImage`. Without the container step,
`packaging/linux/appimage.sh` packs this machine's build, which needs a glibc as new as yours.

### In the browser

```sh
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
cd apps/fluidcraft-web && trunk serve        # http://127.0.0.1:8782
```

`trunk build --release` writes a static site to `dist/web/`. In the browser, Open uses the file
picker, Save downloads the circuit, and the circuit and your settings stay in local storage.

## How the simulation works

Each group of connected ports is a volume; cylinder chambers are volumes that change with the
piston. Valves, throttles and fittings are restrictions with an ISO 6358 sonic conductance. Air
is an ideal gas at constant temperature; oil is nearly incompressible (bulk modulus 700 MPa)
and flows through orifices by `Q = Cd·A·√(2Δp/ρ)`. Everything is integrated at 10 µs steps;
pistons have mass, seal friction and end stops. The 24 V circuit is solved as ideal switches
and loads, analog signals as driven nets. Details: `crates/sim/src/`.

## Licence

MIT OR Apache-2.0. Symbols, icons and examples are original work; the interface uses the IBM Plex
typefaces (SIL OFL) through SolidCraft's MIT/Apache UI kit. See [ATTRIBUTION.md](ATTRIBUTION.md).
FluidCraft is independent and not affiliated with any maker of fluid power equipment or software.

[badge-linux]: https://img.shields.io/badge/Download-Linux%20AppImage-2a7be0?style=for-the-badge&logo=linux&logoColor=white
[badge-web]: https://img.shields.io/badge/Run-in%20the%20browser-123f7d?style=for-the-badge&logo=webassembly&logoColor=white
[linux-appimage]: https://github.com/Elwimen/fluidcraft/releases/latest
